//! Playback: the playhead, GO, running cues, timers and the master bus.
//!
//! The engine owns kira's `AudioManager`. Kira mixes on its own audio thread; this
//! struct only sends it commands, so nothing here can make the audio glitch.
//! The host calls `tick()` every ~10–20 ms to advance timers (pre-waits, follow
//! triggers, attached cues, fade-outs before the out-point) and to read state.
//!
//! The show document is owned by the UI; the engine gets a copy through
//! `set_show` whenever it changes. A cue that is already running keeps the
//! settings it was started with.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use kira::backend::Backend;
use kira::effect::compressor::CompressorBuilder;
use kira::effect::eq_filter::{EqFilterBuilder, EqFilterKind};
use kira::effect::filter::{FilterBuilder, FilterMode};
use kira::sound::streaming::StreamingSoundHandle;
use kira::sound::{FromFileError, PlaybackState};
use kira::track::{MainTrackBuilder, TrackBuilder, TrackHandle};
use kira::{AudioManager, AudioManagerSettings, Decibels, Easing, Panning, StartTime, Tween};
use serde::Serialize;

use crate::dsp::{LimiterBuilder, MeterReading, MeterShared};
use crate::loader::{Loader, Opened, Passes, Want};
use crate::show::{Curve, Cue, Exclusive, Follow, PadMode, Show};
use crate::tone::{self, ToneKind};
use kira::sound::static_sound::StaticSoundHandle;

/// Panic stops everything this fast: no fade, but no click either.
const PANIC_FADE: f64 = 0.005;
/// "Stop the others" on an exclusive cue: just long enough not to click.
const EXCLUSIVE_STOP_FADE: f64 = 0.02;

fn tween(secs: f64, curve: Curve) -> Tween {
    Tween {
        start_time: StartTime::Immediate,
        duration: Duration::from_secs_f64(secs.max(0.0)),
        easing: match curve {
            Curve::Linear => Easing::Linear,
            Curve::SCurve => Easing::InOutPowi(2),
            Curve::Exponential => Easing::InPowi(2),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PendingKind {
    /// Waiting out a cue's pre-wait.
    PreWait,
    /// A follow trigger ("start next cue N s after this one starts").
    Follow,
    /// An attached cue waiting for its moment inside the parent.
    Attached,
}

#[derive(Debug, Clone)]
struct Pending {
    at: f64,
    /// The cue that starts. For a follow: the cue it hangs on; what it starts is looked up when
    /// it is due (see `follow_target`), because the operator may have moved on by then.
    cue_id: String,
    kind: PendingKind,
    /// Attached cues and follows belong to a running instance and die when that is stopped.
    parent: Option<u64>,
    /// The press this belongs to (see `Engine::advance`).
    press: u64,
}

struct Running {
    instance: u64,
    cue: Cue,
    sound: StreamingSoundHandle<FromFileError>,
    track: TrackHandle,
    parent: Option<u64>,
    /// Set when this sound is a soundboard pad.
    pad: Option<String>,
    /// The press this was started by (see `Engine::advance`).
    press: u64,
    /// Set when `sound` holds every pass already (short counted repeats, see loader.rs).
    passes: Option<Passes>,
    /// Length of one pass after trim, seconds.
    len: f64,
    pass: u32,
    last_pos: f64,
    fading_out: bool,
    stopping: bool,
    under: bool,
    vamping: bool,
}

impl Running {
    /// Seconds into the current pass.
    fn position(&self) -> f64 {
        let pos = self.sound.position();
        match self.passes {
            Some(p) if pos >= p.len * f64::from(p.count) => p.len,
            Some(p) => pos % p.len,
            None => pos,
        }
    }

    fn stop(&mut self, fade: f64, curve: Curve) {
        self.sound.stop(tween(fade, curve));
        self.stopping = true;
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningInfo {
    pub instance: u64,
    pub cue_id: String,
    pub number: String,
    pub name: String,
    /// Seconds into the current pass (after trim).
    pub position: f64,
    /// Length of one pass, seconds.
    pub length: f64,
    pub remaining: f64,
    pub pass: u32,
    /// 0 = loops until stopped.
    pub play_count: u32,
    pub under: bool,
    pub vamping: bool,
    pub stopping: bool,
    pub attached: bool,
    /// Pad id when this is a soundboard pad (pads never move the playhead).
    pub pad_id: Option<String>,
    /// This cue ducks the background player while it plays.
    pub duck_bg: bool,
    /// Next song marker ahead of the play position: (label, seconds until it).
    pub next_marker: Option<(String, f64)>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingInfo {
    pub cue_id: String,
    pub kind: PendingKind,
    pub in_secs: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    /// Seconds since the engine started.
    pub clock: f64,
    /// Unix time in milliseconds, for the printed log.
    pub wall_ms: u64,
    pub kind: String,
    pub cue_id: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineState {
    pub clock: f64,
    pub paused: bool,
    pub master_db: f64,
    pub playhead: Option<String>,
    pub running: Vec<RunningInfo>,
    pub pending: Vec<PendingInfo>,
    pub meter: MeterReading,
    /// Log entries added since the previous `state()` call.
    pub new_log: Vec<LogEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GoResult {
    Fired,
    /// Double-press protection swallowed it.
    Ignored,
    /// Nothing standing by.
    EndOfShow,
}

/// What should happen once a sound's file is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartMode {
    /// A cue started by GO, a follow or a pre-wait: also schedules its attached cues and
    /// its "start next after N s" trigger.
    Fire,
    /// Just the sound: pads, headphone preview, crash resume.
    Plain,
}

struct StartReq {
    want: Want,
    cue: Cue,
    parent: Option<u64>,
    pad: Option<String>,
    /// Position in the file to start at (seconds); 0 = from the trim-in point.
    from: f64,
    mode: StartMode,
    press: u64,
    /// Pause was pressed while the file was opening: start on resume, not before.
    hold: bool,
}

pub struct Engine<B: Backend> {
    manager: AudioManager<B>,
    meter: Arc<MeterShared>,
    show: Show,
    base_dir: Option<PathBuf>,
    playhead: Option<String>,
    /// The last cue was fired (or the playhead was put past it). Different from "nothing chosen yet":
    /// only opening another show or picking a cue puts something on standby again.
    at_end: bool,
    /// Counts every cue that starts through the queue (GO, follow, rehearsal). Everything a cue sets in
    /// motion carries its number, so something old can tell that the show has moved on since.
    advance: u64,
    running: Vec<Running>,
    pending: Vec<Pending>,
    clock: f64,
    last_go: Option<f64>,
    next_instance: u64,
    log: VecDeque<LogEntry>,
    unsent_log: usize,
    tone: Option<StaticSoundHandle>,
    /// Files already opened and probed for the next cues, so GO doesn't wait on the disk.
    prepared: Vec<(Want, Opened)>,
    failed_prepare: Vec<Want>,
    /// Opens files on a helper thread; the engine thread never waits for the disk.
    loader: Loader,
    /// Files asked from the loader and not back yet.
    inflight: Vec<Want>,
    /// Sounds that should start as soon as their file is open (GO on a cue that wasn't
    /// pre-opened). They start on the tick the file arrives.
    waiting: Vec<StartReq>,
    /// Files that arrived during a pause, for sounds that start on resume.
    held: Vec<(Want, Result<Opened, String>)>,
    paused: bool,
    master_db: f64,
}

impl<B: Backend> Engine<B> {
    pub fn new(mut settings: AudioManagerSettings<B>, limiter_ceiling_db: f64) -> Result<Self, B::Error> {
        let mut main = MainTrackBuilder::new();
        let limiter = main.add_effect(LimiterBuilder { ceiling_db: limiter_ceiling_db as f32, ..Default::default() });
        settings.main_track_builder = main;
        let manager = AudioManager::new(settings)?;
        Ok(Self {
            manager,
            meter: limiter.meter,
            show: Show::default(),
            base_dir: None,
            playhead: None,
            at_end: false,
            advance: 0,
            running: vec![],
            pending: vec![],
            clock: 0.0,
            last_go: None,
            next_instance: 1,
            log: VecDeque::new(),
            unsent_log: 0,
            tone: None,
            prepared: vec![],
            failed_prepare: vec![],
            loader: Loader::new(),
            inflight: vec![],
            waiting: vec![],
            held: vec![],
            paused: false,
            master_db: 0.0,
        })
    }

    pub fn backend_mut(&mut self) -> &mut B {
        self.manager.backend_mut()
    }

    pub fn show(&self) -> &Show {
        &self.show
    }

    pub fn playhead(&self) -> Option<&str> {
        self.playhead.as_deref()
    }

    /// Replaces the show (the UI calls this after every edit and on open).
    pub fn set_show(&mut self, mut show: Show, base_dir: Option<PathBuf>) {
        show.upgrade(); // a crash-resume file or an old UI may still carry "Fade & GO"
        // The limiter picks up the (possibly changed) ceiling on its next audio block.
        self.meter.set_ceiling_db(show.settings.limiter_ceiling_db as f32);
        if (show.settings.master_db - self.master_db).abs() > 1e-6 {
            self.set_master_db(show.settings.master_db);
        }
        let old = std::mem::replace(&mut self.show, show);
        self.base_dir = base_dir;
        self.failed_prepare.clear();
        // An edit of the show we had (it still shares cues with it), or another show?
        let same_show = old.cues().any(|c| self.show.cue(&c.id).is_some());
        if !(self.at_end && same_show) {
            // Keep the standing-by cue; if it was deleted, the next one that is still there.
            let queue: Vec<&str> = self.show.go_queue().iter().map(|c| c.id.as_str()).collect();
            let old_queue = old.go_queue();
            let from = old_queue.iter().position(|c| Some(&c.id) == self.playhead.as_ref()).unwrap_or(old_queue.len());
            let next = old_queue[from..].iter().map(|c| c.id.as_str()).find(|id| queue.contains(id));
            self.playhead = next.or(queue.first().copied()).map(str::to_string);
            self.at_end = false;
        }
        // Drop timers for cues that no longer exist.
        let show = &self.show;
        self.pending.retain(|p| show.cue(&p.cue_id).is_some());
    }

    /// Moves the playhead without firing anything (Skip to / clicking in Build).
    /// None = the end of the show. A cue that doesn't exist (any more) changes nothing.
    pub fn set_playhead(&mut self, id: Option<String>) {
        if id.as_ref().is_some_and(|id| self.show.cue(id).is_none()) {
            return;
        }
        self.move_playhead(id);
    }

    fn move_playhead(&mut self, id: Option<String>) {
        self.at_end = id.is_none();
        self.playhead = id;
    }

    /// The cue a follow of `cue_id` starts, or None when it must not start anything (any more):
    /// the operator pressed GO since, or chose another cue to stand by. Otherwise an old follow
    /// would play a cue twice or pull the show back.
    /// Make next moves a cue in between and puts it on standby: then the follow starts that one.
    fn follow_target(&self, cue_id: &str, press: u64) -> Option<String> {
        let next = &self.show.next_in_queue(cue_id)?.id;
        (press == self.advance && self.playhead.as_ref() == Some(next)).then(|| next.clone())
    }

    pub fn go(&mut self) -> GoResult {
        let guard = self.show.settings.double_go_ms as f64 / 1000.0;
        if let Some(t) = self.last_go {
            if self.clock - t < guard {
                return GoResult::Ignored;
            }
        }
        let was_paused = self.paused;
        if was_paused {
            // GO while paused resumes everything first, so nothing stays stuck.
            self.toggle_pause_all();
        }
        let Some(id) = self.playhead.clone() else {
            return if was_paused { GoResult::Fired } else { GoResult::EndOfShow };
        };
        self.last_go = Some(self.clock);
        self.go_cue(&id, "go");
        GoResult::Fired
    }

    /// Fires a cue as if GO was pressed on it, and moves the playhead past it.
    fn go_cue(&mut self, id: &str, kind: &str) {
        let Some(cue) = self.show.cue(id).cloned() else { return };
        self.step_past(id);
        self.push_log(kind, Some(&cue), format!("{} {}", cue.number, cue.name));
        let press = self.advance;
        if cue.pre_wait > 0.0 {
            let at = self.clock + cue.pre_wait;
            self.pending.push(Pending { at, cue_id: cue.id, kind: PendingKind::PreWait, parent: None, press });
        } else {
            self.fire(&cue, None, press);
        }
    }

    /// The show moves on past this cue: the next one stands by, and follows from before are over.
    fn step_past(&mut self, id: &str) {
        self.advance += 1;
        self.move_playhead(self.show.next_in_queue(id).map(|c| c.id.clone()));
        self.pending.retain(|p| p.kind != PendingKind::Follow);
    }

    fn fire(&mut self, cue: &Cue, parent: Option<u64>, press: u64) {
        self.request_start(cue.clone(), parent, None, 0.0, StartMode::Fire, press);
    }

    /// An exclusive cue has just started: everything from before it stops or fades, including what
    /// is still waiting to start. Done now and not at GO, so a pre-wait leaves the old sound playing
    /// until the new one is there, and a file that can't be opened doesn't leave the hall silent.
    fn stop_the_others(&mut self, cue: &Cue, instance: u64, press: u64) {
        let fade = match cue.exclusive {
            Exclusive::Off => return,
            Exclusive::Stop => EXCLUSIVE_STOP_FADE,
            Exclusive::Fade | Exclusive::Crossfade => cue.exclusive_secs.max(EXCLUSIVE_STOP_FADE),
        };
        for r in self.running.iter_mut().filter(|r| r.instance != instance && !r.stopping) {
            // Not what the operator started after this cue (while it waited out its pre-wait).
            if r.press < press || r.pad.is_some() {
                r.stop(fade, r.cue.curve);
            }
        }
        self.pending.retain(|p| p.press >= press);
        self.waiting.retain(|w| w.press >= press);
    }

    fn want(&self, cue: &Cue) -> Want {
        Want::new(self.show.resolve(self.base_dir.as_deref(), &cue.file), cue)
    }

    /// Starts a sound now if its file is already open, otherwise as soon as the loader has it.
    /// Never touches the disk itself.
    fn request_start(&mut self, cue: Cue, parent: Option<u64>, pad: Option<String>, from: f64, mode: StartMode, press: u64) {
        let want = self.want(&cue);
        let req = StartReq { want: want.clone(), cue, parent, pad, from, mode, press, hold: false };
        if let Some(i) = self.prepared.iter().position(|(w, _)| *w == want) {
            let (_, opened) = self.prepared.remove(i);
            self.begin(req, Ok(opened));
            return;
        }
        self.ask_loader(want);
        self.waiting.push(req);
    }

    /// Asks for a file, unless it is on its way already.
    fn ask_loader(&mut self, want: Want) {
        if !self.inflight.contains(&want) {
            self.inflight.push(want.clone());
            self.loader.request(want);
        }
    }

    /// The file is open (or failed): start the sound and, for a fired cue, schedule what hangs on it.
    fn begin(&mut self, req: StartReq, opened: Result<Opened, String>) {
        let started = opened.and_then(|o| self.start_opened(&req, o));
        let StartReq { cue, parent, pad, from, mode, press, .. } = req;
        match started {
            Ok(instance) => {
                if mode == StartMode::Fire {
                    if parent.is_none() {
                        self.stop_the_others(&cue, instance, press);
                    }
                    self.schedule_after_start(&cue, instance, from, press);
                }
            }
            Err(e) => {
                let label = if pad.is_some() { format!("pad {}", cue.name) } else { format!("{} {}", cue.number, cue.name) };
                self.push_log("skip", Some(&cue), format!("{label}: {e}"));
                // A missing file must not stall an automatic sequence.
                if mode == StartMode::Fire
                    && parent.is_none()
                    && matches!(cue.follow, Follow::AfterEnd | Follow::AfterStart { .. })
                {
                    if let Some(next) = self.follow_target(&cue.id, press) {
                        self.go_cue(&next, "auto");
                    }
                }
            }
        }
    }

    /// Attached cues and "start the next cue N s after this one starts", measured from where
    /// the cue really started: normally the trim-in point, in rehearsal a marker further on.
    /// Anything whose moment already lies before the start point is skipped.
    fn schedule_after_start(&mut self, cue: &Cue, instance: u64, from: f64, press: u64) {
        let started_at = from.max(cue.trim_in);
        let children: Vec<Cue> = self.show.children_of(&cue.id).cloned().collect();
        for ch in children {
            let due = ch.attach.as_ref().map(|a| a.at).unwrap_or(0.0) - started_at;
            if due >= 0.0 {
                self.pending.push(Pending {
                    at: self.clock + due + ch.pre_wait,
                    cue_id: ch.id.clone(),
                    kind: PendingKind::Attached,
                    parent: Some(instance),
                    press,
                });
            }
        }
        if let Follow::AfterStart { delay } = cue.follow {
            let remaining = delay.max(0.0) - (started_at - cue.trim_in);
            if remaining >= 0.0 && press == self.advance {
                self.pending.push(Pending {
                    at: self.clock + remaining,
                    cue_id: cue.id.clone(),
                    kind: PendingKind::Follow,
                    parent: Some(instance),
                    press,
                });
            }
        }
    }

    /// Picks up files the loader finished. Never blocks.
    fn poll_loader(&mut self) {
        while let Some((want, result)) = self.loader.try_recv() {
            self.inflight.retain(|w| *w != want);
            self.deliver(want, result);
        }
    }

    /// An opened file (or the reason it can't be): for a sound that waits for it, or for later.
    fn deliver(&mut self, want: Want, result: Result<Opened, String>) {
        // A sound that may start now goes first; then one that waits for the end of a pause.
        if let Some(i) = self.waiting.iter().position(|w| w.want == want && !w.hold) {
            let req = self.waiting.remove(i);
            // Another sound waits for the same file (a cue and its pad, say): ask again.
            if self.waiting.iter().any(|w| w.want == want) {
                self.ask_loader(want);
            }
            self.begin(req, result);
        } else if self.waiting.iter().any(|w| w.want == want) {
            self.held.push((want, result));
        } else {
            match result {
                Ok(opened) => self.prepared.push((want, opened)),
                // Missing or unreadable: GO will log it. Don't keep retrying.
                Err(_) => self.failed_prepare.push(want),
            }
        }
    }

    /// Starts one sound from an already-opened file (no disk access here). `from` is a
    /// position in the file (seconds) to start at instead of the trim-in point
    /// (rehearsal, resume after a crash).
    fn start_opened(&mut self, req: &StartReq, opened: Opened) -> Result<u64, String> {
        let StartReq { cue, parent, pad, from, press, .. } = req;
        let (parent, pad, from) = (*parent, pad.clone(), *from);
        let Opened { data, passes } = opened;
        let (start, len, data) = match passes {
            Some(p) => (p.start, p.len, data),
            None => {
                let file_len = data.unsliced_duration().as_secs_f64();
                let start = cue.trim_in.clamp(0.0, file_len);
                let end = cue.trim_out.unwrap_or(file_len).clamp(start, file_len);
                (start, end - start, data.slice(start..end))
            }
        };

        let mut data = data
            .volume(Decibels(cue.level_db(&self.show.settings) as f32))
            .panning(Panning(cue.pan.clamp(-1.0, 1.0) as f32));
        if from > start {
            data = data.start_position((from - start).min(len));
        }
        // A crossfade cue fades in over the crossfade time (or its own fade-in, if that is longer).
        // Only when it starts as a GO/follow cue: attached cues and pads never crossfade.
        let fade_in = if cue.exclusive == Exclusive::Crossfade && parent.is_none() && pad.is_none() {
            cue.fade_in.max(cue.exclusive_secs)
        } else {
            cue.fade_in
        };
        if fade_in > 0.0 && from <= start {
            data = data.fade_in_tween(tween(fade_in, cue.curve));
        }
        let vamping = cue.vamp.is_some_and(|v| v.on && v.b > v.a);
        if vamping {
            let v = cue.vamp.unwrap();
            data = data.loop_region((v.a - start).max(0.0)..(v.b - start).min(len));
        } else if cue.play_count != 1 && passes.is_none() {
            data = data.loop_region(0.0..len);
        }

        let mut tb = TrackBuilder::new();
        if let Some(hz) = cue.hpf {
            tb.add_effect(FilterBuilder::new().mode(FilterMode::HighPass).cutoff(hz).resonance(0.0));
        }
        for (i, b) in cue.eq.iter().enumerate() {
            if b.on && b.gain_db.abs() > 0.01 {
                let kind = match i {
                    0 => EqFilterKind::LowShelf,
                    3 => EqFilterKind::HighShelf,
                    _ => EqFilterKind::Bell,
                };
                tb.add_effect(EqFilterBuilder::new(kind, b.freq, Decibels(b.gain_db as f32), b.q));
            }
        }
        if cue.comp.on {
            let c = cue.comp;
            tb.add_effect(
                CompressorBuilder::new()
                    .threshold(c.threshold_db)
                    .ratio(c.ratio)
                    .attack_duration(Duration::from_secs_f64(c.attack_ms / 1000.0))
                    .release_duration(Duration::from_secs_f64(c.release_ms / 1000.0))
                    .makeup_gain(Decibels(c.makeup_db as f32)),
            );
        }
        let mut track = self.manager.add_sub_track(tb).map_err(|e| format!("too many cues playing: {e}"))?;
        let sound = track.play(data).map_err(|e| format!("cannot play: {e}"))?;

        let instance = self.next_instance;
        self.next_instance += 1;
        self.running.push(Running {
            instance,
            cue: cue.clone(),
            sound,
            track,
            parent,
            pad,
            press: *press,
            passes,
            len,
            pass: 1,
            last_pos: 0.0,
            fading_out: false,
            stopping: false,
            under: false,
            vamping,
        });
        Ok(instance)
    }

    /// Advances timers and housekeeping. `dt` is seconds since the last tick.
    pub fn tick(&mut self, dt: f64) {
        self.clock += dt;
        self.poll_loader();
        if self.paused {
            // Hold every timer: shift them forward by the time spent paused.
            for p in &mut self.pending {
                p.at += dt;
            }
        }

        // Due timers, earliest first.
        self.pending.sort_by(|a, b| a.at.total_cmp(&b.at));
        while self.pending.first().is_some_and(|p| p.at <= self.clock) {
            let p = self.pending.remove(0);
            let Some(cue) = self.show.cue(&p.cue_id).cloned() else { continue };
            match p.kind {
                PendingKind::PreWait => self.fire(&cue, None, p.press),
                PendingKind::Follow => {
                    if let Some(next) = self.follow_target(&cue.id, p.press) {
                        self.go_cue(&next, "auto");
                    }
                }
                PendingKind::Attached => {
                    if self.running.iter().any(|r| Some(r.instance) == p.parent && !r.stopping) {
                        self.push_log("attached", Some(&cue), format!("{} {}", cue.number, cue.name));
                        self.fire(&cue, p.parent, p.press);
                    }
                }
            }
        }

        let mut finished: Vec<(u64, bool)> = vec![];
        for r in &mut self.running {
            let pos = r.sound.position();
            // A position that jumps back means the loop region wrapped: one pass done.
            // Note: kira's streaming decoder buffers ~0.34 s ahead (16 384 frames at
            // 48 kHz), so loop changes land that much later. Fine for passes longer
            // than that; short counted repeats don't loop at all (see loader.rs).
            if let Some(p) = r.passes {
                r.pass = ((pos / p.len) as u32 + 1).min(p.count);
            } else if !r.vamping && pos + 0.05f64.min(r.len / 2.0) < r.last_pos {
                r.pass += 1;
                if r.cue.play_count != 0 && r.pass >= r.cue.play_count {
                    r.sound.set_loop_region(None);
                }
            }
            r.last_pos = pos;
            let last_pass = r.cue.play_count != 0 && r.pass >= r.cue.play_count;
            let left = r.len - r.position();
            if last_pass && !r.vamping && !r.fading_out && !r.stopping && r.cue.fade_out > 0.0 && left <= r.cue.fade_out {
                r.sound.stop(tween(left.max(0.01), r.cue.curve));
                r.fading_out = true;
            }
            if r.sound.state() == PlaybackState::Stopped {
                finished.push((r.instance, r.stopping));
            }
        }

        for (instance, stopped_by_operator) in finished {
            let Some(i) = self.running.iter().position(|r| r.instance == instance) else { continue };
            let r = self.running.remove(i);
            // It ended by itself: its attached cues stop, but "start the next one 15 s after this one
            // starts" still counts when the cue itself was shorter than that.
            self.stop_children(instance, true);
            if !stopped_by_operator && r.parent.is_none() && r.pad.is_none() && r.cue.follow == Follow::AfterEnd {
                if let Some(next) = self.follow_target(&r.cue.id, r.press) {
                    self.go_cue(&next, "auto");
                }
            }
        }
        self.prepare_upcoming();
    }

    /// Has the files of the standing-by cue, the two after it and their attached cues opened
    /// ahead of time (on the loader thread), so GO starts at once.
    fn prepare_upcoming(&mut self) {
        let mut wanted: Vec<Want> = vec![];
        let mut id = self.playhead.clone();
        for _ in 0..3 {
            let Some(cid) = id else { break };
            if let Some(c) = self.show.cue(&cid) {
                wanted.push(self.want(c));
                for ch in self.show.children_of(&cid) {
                    wanted.push(self.want(ch));
                }
            }
            id = self.show.next_in_queue(&cid).map(|c| c.id.clone());
        }
        self.prepared.retain(|(w, _)| wanted.contains(w));
        // Ask the loader for every upcoming file that isn't open or on its way yet.
        for want in wanted {
            if !self.prepared.iter().any(|(w, _)| *w == want) && !self.failed_prepare.contains(&want) {
                self.ask_loader(want);
            }
        }
    }

    /// `ended`: the parent played to its end, so its follow timer stays.
    fn stop_children(&mut self, parent: u64, ended: bool) {
        self.pending.retain(|p| p.parent != Some(parent) || (ended && p.kind == PendingKind::Follow));
        self.waiting.retain(|w| w.parent != Some(parent));
        let mut kids = vec![];
        for r in self.running.iter_mut().filter(|r| r.parent == Some(parent) && !r.stopping) {
            r.stop(r.cue.stop_fade, r.cue.curve);
            kids.push(r.instance);
        }
        for k in kids {
            self.stop_children(k, false);
        }
    }

    /// Stops one running cue (and what hangs on it) with its own stop fade.
    pub fn stop_cue(&mut self, cue_id: &str) {
        let ids: Vec<u64> = self.running.iter().filter(|r| r.cue.id == cue_id && !r.stopping).map(|r| r.instance).collect();
        for id in ids {
            if let Some(r) = self.running.iter_mut().find(|r| r.instance == id) {
                r.stop(r.cue.stop_fade, r.cue.curve);
                let c = r.cue.clone();
                self.push_log("stop", Some(&c), format!("{} {}", c.number, c.name));
            }
            self.stop_children(id, false);
        }
        self.pending.retain(|p| p.cue_id != cue_id);
        self.waiting.retain(|w| w.cue.id != cue_id);
    }

    /// The normal way to end things: everything fades over the stop-all time.
    pub fn stop_all(&mut self) {
        let fade = self.show.settings.stop_all_fade;
        self.stop_everything(fade, Curve::SCurve);
        self.push_log("stopAll", None, "Stop all".into());
    }

    /// Emergency: everything cut at once; pre-waits and follow triggers cancelled.
    pub fn panic(&mut self) {
        self.stop_everything(PANIC_FADE, Curve::Linear);
        self.push_log("panic", None, "Panic".into());
    }

    fn stop_everything(&mut self, fade: f64, curve: Curve) {
        self.paused = false;
        for r in &mut self.running {
            r.stop(fade, curve);
        }
        self.pending.clear();
        // Nothing that is still waiting for its file may start after Stop all / Panic.
        self.waiting.clear();
        self.held.clear();
        self.stop_tone();
    }

    /// Soundboard pad press. Pads play through the same chain and limiter as cues,
    /// never move the playhead, and Stop all / Panic stop them too.
    pub fn play_pad(&mut self, pad_id: &str) {
        let Some(pad) = self.show.pads.iter().find(|p| p.id == pad_id).cloned() else { return };
        let playing: Vec<u64> =
            self.running.iter().filter(|r| r.pad.as_deref() == Some(pad_id) && !r.stopping).map(|r| r.instance).collect();
        for r in self.running.iter_mut().filter(|r| playing.contains(&r.instance)) {
            let fade = if pad.mode == PadMode::OneShot { 0.02 } else { r.cue.stop_fade };
            r.stop(fade, r.cue.curve);
        }
        // A toggle/loop pad whose file is still opening counts as "on" too.
        let was_waiting = self.waiting.iter().any(|w| w.pad.as_deref() == Some(pad_id));
        self.waiting.retain(|w| w.pad.as_deref() != Some(pad_id));
        if (!playing.is_empty() || was_waiting) && pad.mode != PadMode::OneShot {
            self.push_log("pad", Some(&pad.cue), format!("pad {} off", pad.cue.name));
            return;
        }
        let mut cue = pad.cue.clone();
        cue.follow = Follow::None;
        cue.play_count = if pad.mode == PadMode::Loop { 0 } else { 1 };
        self.push_log("pad", Some(&cue), format!("pad {}", cue.name));
        self.request_start(cue, None, Some(pad.id.clone()), 0.0, StartMode::Plain, self.advance);
    }

    /// Rehearsal: start a cue at a point inside it (a marker), as if GO was pressed.
    /// The playhead moves on past it; follow triggers and attached cues still work.
    pub fn go_from(&mut self, cue_id: &str, at: f64) {
        let Some(cue) = self.show.cue(cue_id).cloned() else { return };
        self.step_past(cue_id);
        self.push_log("rehearsal", Some(&cue), format!("{} {} from {:.1} s", cue.number, cue.name, at));
        // Fire mode: attached cues and follow triggers still happen, measured from `at`.
        self.request_start(cue, None, None, at, StartMode::Fire, self.advance);
    }

    /// Plays one cue on its own: no playhead, no follow, no attached cues.
    /// Used for headphone preview (on a second engine) and for resuming after a crash.
    /// The file is opened on the loader thread, so the sound starts a tick or two later;
    /// if it can't be opened, that shows up in the log as a "skip".
    pub fn play_one(&mut self, cue: &Cue, at: f64) -> Result<(), String> {
        let mut c = cue.clone();
        c.follow = Follow::None;
        self.request_start(c, None, None, at, StartMode::Plain, self.advance);
        Ok(())
    }

    /// True while a started sound is still waiting for its file to open.
    pub fn is_loading(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// True while the loader thread still has files to open, including cues opened ahead of GO.
    /// Only the tests use it: they wait for the loader so a busy machine can't change their outcome.
    pub fn loader_busy(&self) -> bool {
        !self.inflight.is_empty() || self.waiting.iter().any(|w| !w.hold)
    }

    /// Calibration or line-check tone on the show output.
    /// `hz`: the sine's frequency (ignored for pink noise).
    pub fn start_tone(&mut self, kind: ToneKind, target_lufs: f64, hz: f32) {
        self.stop_tone();
        let data = tone::make(kind, target_lufs, hz);
        match self.manager.play(data) {
            Ok(h) => {
                self.tone = Some(h);
                self.push_log("tone", None, format!("tone {kind:?} on"));
            }
            Err(e) => self.push_log("skip", None, format!("tone: {e}")),
        }
    }

    pub fn stop_tone(&mut self) {
        if let Some(mut h) = self.tone.take() {
            h.stop(tween(0.2, Curve::Linear));
        }
    }

    pub fn tone_playing(&self) -> bool {
        self.tone.as_ref().is_some_and(|h| h.state() != PlaybackState::Stopped)
    }

    /// Under (U): drop the cue to its under level, or bring it back up.
    pub fn toggle_under(&mut self, cue_id: Option<&str>) {
        let s = &self.show.settings;
        let (fade, default_under) = (s.under_fade, s.under_db);
        let target = cue_id.map(str::to_string).or_else(|| {
            self.running.iter().rev().find(|r| !r.stopping && r.parent.is_none()).map(|r| r.cue.id.clone())
        });
        let Some(target) = target else { return };
        for r in self.running.iter_mut().filter(|r| r.cue.id == target && !r.stopping) {
            r.under = !r.under;
            let db = if r.under { r.cue.under_db.unwrap_or(default_under) } else { 0.0 };
            r.track.set_volume(Decibels(db as f32), tween(fade, Curve::SCurve));
        }
    }

    /// Release (V): the vamp loop stops repeating and the song plays on.
    pub fn release_vamp(&mut self, cue_id: Option<&str>) {
        for r in self.running.iter_mut().filter(|r| r.vamping && cue_id.is_none_or(|id| id == r.cue.id)) {
            r.vamping = false;
            if r.cue.play_count == 1 {
                r.sound.set_loop_region(None);
            } else {
                r.sound.set_loop_region(0.0..r.len);
            }
            r.last_pos = r.sound.position();
        }
    }

    /// Adds a line to the show log from the host (crash resume, output fallback).
    pub fn note(&mut self, kind: &str, text: String) {
        self.push_log(kind, None, text);
    }

    /// Pause all (P): every running cue and pad holds its place; pre-wait and follow
    /// timers hold too. Press again to resume. Panic and Stop all still work while paused.
    pub fn toggle_pause_all(&mut self) -> bool {
        self.paused = !self.paused;
        let fade = tween(0.3, Curve::SCurve);
        for r in self.running.iter_mut().filter(|r| !r.stopping) {
            if self.paused {
                r.sound.pause(fade);
            } else {
                r.sound.resume(fade);
            }
        }
        // A sound whose file was still opening holds too, and starts on resume.
        for w in &mut self.waiting {
            w.hold = self.paused;
        }
        if !self.paused {
            for (want, result) in std::mem::take(&mut self.held) {
                self.deliver(want, result);
            }
        }
        self.push_log(if self.paused { "pause" } else { "resume" }, None, if self.paused { "Pause all".into() } else { "Resume all".into() });
        self.paused
    }

    /// Master fader, in dB (0 = unity). Sits before the limiter.
    pub fn set_master_db(&mut self, db: f64) {
        self.master_db = db.clamp(-60.0, 10.0);
        let v = if self.master_db <= -59.9 { Decibels::SILENCE } else { Decibels(self.master_db as f32) };
        self.manager.main_track().set_volume(v, tween(0.05, Curve::Linear));
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Something plays, or is about to (a timer runs, a file is being opened).
    pub fn is_playing(&self) -> bool {
        !self.running.is_empty() || !self.pending.is_empty() || !self.waiting.is_empty()
    }

    /// Every sound that plays now, pads included.
    pub fn running(&self) -> Vec<RunningInfo> {
        self.running
            .iter()
            .map(|r| {
                let pos = r.position();
                let abs = r.cue.trim_in + pos;
                let next_marker = r
                    .cue
                    .markers
                    .iter()
                    .filter(|m| m.t > abs)
                    .min_by(|a, b| a.t.total_cmp(&b.t))
                    .map(|m| (m.label.clone(), m.t - abs));
                let passes_left = if r.cue.play_count == 0 { 0 } else { r.cue.play_count.saturating_sub(r.pass) };
                RunningInfo {
                    instance: r.instance,
                    cue_id: r.cue.id.clone(),
                    number: r.cue.number.clone(),
                    name: r.cue.name.clone(),
                    position: pos,
                    length: r.len,
                    remaining: (r.len - pos).max(0.0) + passes_left as f64 * r.len,
                    pass: r.pass,
                    play_count: r.cue.play_count,
                    under: r.under,
                    vamping: r.vamping,
                    stopping: r.stopping,
                    attached: r.parent.is_some(),
                    pad_id: r.pad.clone(),
                    duck_bg: r.cue.duck_bg && !r.stopping,
                    next_marker,
                }
            })
            .collect()
    }

    /// The timers that will start something. A follow that is out of date (see `follow_target`) isn't one.
    fn pending(&self) -> Vec<PendingInfo> {
        self.pending
            .iter()
            .filter_map(|p| {
                let cue_id = match p.kind {
                    PendingKind::Follow => self.follow_target(&p.cue_id, p.press)?,
                    _ => p.cue_id.clone(),
                };
                Some(PendingInfo { cue_id, kind: p.kind, in_secs: (p.at - self.clock).max(0.0) })
            })
            .collect()
    }

    pub fn state(&mut self) -> EngineState {
        let new_log: Vec<LogEntry> = self.log.iter().skip(self.log.len() - self.unsent_log).cloned().collect();
        self.unsent_log = 0;
        EngineState {
            clock: self.clock,
            paused: self.paused,
            master_db: self.master_db,
            playhead: self.playhead.clone(),
            running: self.running(),
            pending: self.pending(),
            meter: self.meter.take(),
            new_log,
        }
    }

    fn push_log(&mut self, kind: &str, cue: Option<&Cue>, text: String) {
        let wall_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        self.log.push_back(LogEntry { clock: self.clock, wall_ms, kind: kind.into(), cue_id: cue.map(|c| c.id.clone()), text });
        self.unsent_log += 1;
        while self.log.len() > 1000 {
            self.log.pop_front();
            self.unsent_log = self.unsent_log.min(self.log.len());
        }
    }
}
