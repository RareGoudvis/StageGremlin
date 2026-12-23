//! Brings a background player back when it dies by itself.
//!
//! Each player is a web page in its own browser engine (window.rs). That engine can crash, run out
//! of memory or hang after hours of playing. The window then stays open but is dead: blank, silent,
//! and clicking the service again only shows the same dead window. Two ways we notice:
//!
//! - WebView2 tells us its process stopped (`watch_engine` in window.rs): certain. At once for a
//!   crashed page; for a whole engine it can take 15 s or more, so the next one usually wins then.
//! - The page was playing and stopped reporting (it reports twice a second) for `SILENT_FOR`.
//!
//! Then: close the dead window, open a new one on the same page and, when it was playing, press play
//! again with a fade-in. The UI gets `bg://rescue` for a toast and a line in the "What happened" log.
//! More than `MAX_TIMES` within `WITHIN` means something is really wrong: we stop trying and say so.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Url};

use super::{window, BgHandle, BgSource, Inner, PageReport};

/// A playing page that has not reported for this long is dead.
const SILENT_FOR: Duration = Duration::from_secs(10);
const MAX_TIMES: usize = 3;
const WITHIN: Duration = Duration::from_secs(10 * 60);

/// Per service: is a rescue going on, and when were the earlier ones.
#[derive(Default)]
pub struct Rescues {
    busy: HashMap<BgSource, bool>,
    times: HashMap<BgSource, Vec<Instant>>,
    /// When each page last reported.
    heard: HashMap<BgSource, Instant>,
    last_look: Option<Instant>,
    /// Counts rescued windows: the Background screen puts a new window in place when this changes.
    pub count: u32,
}

impl Rescues {
    pub fn heard(&mut self, source: BgSource, now: Instant) {
        self.heard.insert(source, now);
    }

    /// The operator closed this player: stop rescuing it.
    pub fn forget(&mut self, source: BgSource) {
        self.busy.remove(&source);
        self.heard.remove(&source);
    }

    fn is_busy(&self, source: BgSource) -> bool {
        self.busy.get(&source).copied().unwrap_or(false)
    }

    /// May we try (again)? Notes the attempt when yes.
    fn begin(&mut self, source: BgSource, now: Instant) -> bool {
        let times = self.times.entry(source).or_default();
        times.retain(|t| now.duration_since(*t) < WITHIN);
        if times.len() >= MAX_TIMES {
            return false;
        }
        times.push(now);
        self.busy.insert(source, true);
        true
    }

    /// Players that were playing and went quiet. Called often by the volume thread.
    pub fn gone_quiet(&mut self, playing: &[BgSource], now: Instant) -> Vec<BgSource> {
        // The laptop slept (or this thread was held up): nobody could report, so start counting anew.
        if self.last_look.is_some_and(|t| now.duration_since(t) > Duration::from_secs(2)) {
            self.heard.values_mut().for_each(|t| *t = now);
        }
        self.last_look = Some(now);
        let quiet: Vec<BgSource> = playing
            .iter()
            .copied()
            .filter(|s| !self.is_busy(*s) && self.heard.get(s).is_some_and(|t| now.duration_since(*t) > SILENT_FOR))
            .collect();
        for s in &quiet {
            self.heard.remove(s); // report it once
        }
        quiet
    }
}

/// `bg://rescue`: what the UI tells the operator.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Notice {
    source: BgSource,
    /// "reopened", "playing" (music runs again), "notPlaying" (open, but play didn't work) or "gaveUp".
    state: &'static str,
    /// Why it stopped, technical, for the log.
    reason: String,
}

fn tell(app: &AppHandle, source: BgSource, state: &'static str, reason: &str) {
    let _ = app.emit("bg://rescue", Notice { source, state, reason: reason.to_string() });
}

/// Was this service making sound in our own window (so not paused, faded away, or on the box)?
fn was_playing(s: &Inner, source: BgSource) -> bool {
    let active_silenced = s.silent && window::active() == Some(source);
    s.pages.get(&source).is_some_and(|p| p.playing && p.remote.is_none()) && !s.mixer.is_held(source) && !active_silenced
}

/// The page went quiet. Only a page still on the service's own site counts: a sign-in page elsewhere
/// (accounts.spotify.com) is not allowed to report, and closing that would be maddening.
pub fn page_quiet(app: &AppHandle, source: BgSource) {
    let app = app.clone();
    // Asking the window for its address waits for the main thread: never do that on the volume thread.
    std::thread::spawn(move || {
        let Some(win) = app.get_webview_window(&window::label(source)) else { return };
        match win.url() {
            Ok(u) if !window::link_allowed(source, &u) => {}
            // No address at all: the engine behind the window is gone.
            _ => player_died(&app, source, "the page stopped answering".into()),
        }
    });
}

/// Reopens a dead player. Returns at once; the work happens on its own thread.
pub fn player_died(app: &AppHandle, source: BgSource, reason: String) {
    let app = app.clone();
    std::thread::spawn(move || rescue(&app, source, &reason));
}

fn rescue(app: &AppHandle, source: BgSource, reason: &str) {
    let Some(handle) = app.try_state::<BgHandle>() else { return };
    // Closing the app, or the player was closed on purpose meanwhile.
    if app.get_webview_window("main").is_none() {
        return;
    }
    let Some(dead) = app.get_webview_window(&window::label(source)) else { return };

    let (allowed, play, url) = {
        let mut s = handle.lock();
        if s.rescues.is_busy(source) {
            return; // one crash can be reported more than once
        }
        let play = was_playing(&s, source);
        let url = s.pages.get(&source).and_then(|p| p.url.as_deref()).and_then(|u| Url::parse(u).ok());
        let allowed = s.rescues.begin(source, Instant::now());
        // Until the new page reports, nothing plays: don't let the screen say otherwise.
        s.pages.insert(source, PageReport::default());
        if window::active() == Some(source) {
            s.page = PageReport::default();
        }
        (allowed, play, url)
    };
    eprintln!("[background] {source:?} died: {reason}");

    // On the Background screen the player has no frame; that screen puts the new one in place itself.
    let show = dead.is_visible().unwrap_or(false) && dead.is_decorated().unwrap_or(true);
    let _ = dead.destroy();
    if !wait_until(Duration::from_secs(5), || app.get_webview_window(&window::label(source)).is_none()) || !allowed {
        give_up(app, &handle, source, reason);
        return;
    }

    // The same page (playlist) when it is one we may open, else the service's start page.
    let url = url.filter(|u| window::link_allowed(source, u)).or_else(|| Url::parse(window::source_url(source)).ok());
    let Some(url) = url else { return };
    let mut opened = false;
    for _ in 0..3 {
        if !handle.lock().rescues.is_busy(source) {
            return; // closed by the operator
        }
        // The operator may have clicked the service already: then it's open again.
        opened = app.get_webview_window(&window::label(source)).is_some() || window::create(app, source, show, false, url.clone()).is_ok();
        if opened {
            break;
        }
        // The dead engine may still hold its data folder for a moment.
        std::thread::sleep(Duration::from_secs(2));
    }
    if !opened {
        give_up(app, &handle, source, reason);
        return;
    }
    {
        let mut s = handle.lock();
        s.rescues.count += 1;
        s.rescues.busy.remove(&source);
        s.error = None;
    }
    if !play {
        tell(app, source, "reopened", reason);
        return;
    }
    let state = if press_play(app, &handle, source) { "playing" } else { "notPlaying" };
    tell(app, source, state, reason);
}

/// Waits for the new page, fades in and presses play, a few times: a web player needs a moment
/// before its buttons work.
fn press_play(app: &AppHandle, handle: &BgHandle, source: BgSource) -> bool {
    let playing = || handle.lock().pages.get(&source).is_some_and(|p| p.playing);
    let open = || app.get_webview_window(&window::label(source)).is_some();
    // Reporting again = loaded (its address is only filled in by a real report).
    wait_until(Duration::from_secs(30), || !open() || handle.lock().pages.get(&source).is_some_and(|p| p.url.is_some()));
    for attempt in 0..5 {
        std::thread::sleep(Duration::from_secs(2));
        // Closed or faded away by the operator meanwhile: leave it.
        if !open() || (attempt > 0 && handle.lock().mixer.is_held(source)) {
            return false;
        }
        if playing() {
            return true;
        }
        {
            let mut s = handle.lock();
            if attempt == 0 {
                let fade = s.config.restore_time;
                s.mixer.fade_in(source, fade, Instant::now());
            }
            s.evals_on.push((source, "window.__cueplayBg && window.__cueplayBg.resume()".into()));
        }
        if wait_until(Duration::from_secs(4), playing) {
            return true;
        }
    }
    false
}

fn give_up(app: &AppHandle, handle: &BgHandle, source: BgSource, reason: &str) {
    let mut s = handle.lock();
    s.rescues.busy.remove(&source);
    s.open = window::get(app).is_some();
    drop(s);
    tell(app, source, "gaveUp", reason);
}

fn wait_until(limit: Duration, done: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    done()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SP: BgSource = BgSource::Spotify;
    const S: Duration = Duration::from_secs(1);

    /// Looks once a second, like the volume thread (which looks far more often), up to `to`.
    fn look(r: &mut Rescues, t0: Instant, from: u32, to: u32, playing: &[BgSource]) -> Vec<BgSource> {
        (from..=to).flat_map(|i| r.gone_quiet(playing, t0 + S * i)).collect()
    }

    #[test]
    fn a_playing_page_that_goes_quiet_is_reported_once() {
        let (mut r, t0) = (Rescues::default(), Instant::now());
        r.heard(SP, t0);
        assert!(look(&mut r, t0, 0, 10, &[SP]).is_empty(), "still within the limit");
        assert_eq!(look(&mut r, t0, 11, 60, &[SP]), vec![SP]);
    }

    #[test]
    fn paused_pages_and_a_sleeping_laptop_are_left_alone() {
        let (mut r, t0) = (Rescues::default(), Instant::now());
        r.heard(SP, t0);
        assert!(look(&mut r, t0, 0, 60, &[]).is_empty(), "not playing");
        let (mut r, t0) = (Rescues::default(), Instant::now());
        r.heard(SP, t0);
        r.gone_quiet(&[SP], t0);
        // Lid closed for an hour: the page gets a fresh 10 s after waking up.
        assert!(look(&mut r, t0, 3600, 3608, &[SP]).is_empty());
    }

    #[test]
    fn stops_trying_after_three_times_in_ten_minutes() {
        let (mut r, t0) = (Rescues::default(), Instant::now());
        for i in 0..3 {
            assert!(r.begin(SP, t0 + S * i));
        }
        assert!(!r.begin(SP, t0 + S * 4));
        assert!(r.begin(SP, t0 + S * 700), "long after: a new chance");
    }
}
