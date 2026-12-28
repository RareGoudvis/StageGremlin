//! Closing the main window (the X, Alt+F4) with unsaved work or in the middle of a show.
//!
//! The UI knows whether there is something to lose and says so with `window_ask_before_close`.
//! While that is on, a close request goes to the UI (`app://close`), which asks Save / Don't save /
//! Cancel and then calls `window_close`. If the UI doesn't answer (it hangs or crashed), a second
//! try closes the window after all, so it can never get stuck open.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, State, Window, WindowEvent};

/// How long the UI gets to react before another click on the X simply closes.
const UI_ANSWERS_WITHIN: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct CloseGuard(Mutex<Guard>);

#[derive(Default)]
struct Guard {
    ask: bool,
    /// A close request the UI has not reacted to yet.
    unanswered: Option<Instant>,
}

impl Guard {
    /// The window wants to close: true = let it.
    fn may_close(&mut self, now: Instant) -> bool {
        if !self.ask || self.unanswered.is_some_and(|t| now.duration_since(t) > UI_ANSWERS_WITHIN) {
            return true;
        }
        self.unanswered.get_or_insert(now);
        false
    }
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != "main" {
        return;
    }
    if let WindowEvent::CloseRequested { api, .. } = event {
        if !lock(&window.state::<CloseGuard>()).may_close(Instant::now()) {
            api.prevent_close();
            let _ = window.emit("app://close", ());
        }
    }
}

/// `on`: there are unsaved changes, or a show is running.
#[tauri::command]
pub fn window_ask_before_close(guard: State<'_, CloseGuard>, on: bool) {
    lock(&guard).ask = on;
}

/// The UI got `app://close` and is asking the operator.
#[tauri::command]
pub fn window_close_seen(guard: State<'_, CloseGuard>) {
    lock(&guard).unanswered = None;
}

/// The operator chose to close.
#[tauri::command]
pub async fn window_close(app: AppHandle, guard: State<'_, CloseGuard>) -> Result<(), String> {
    lock(&guard).ask = false;
    app.get_webview_window("main").ok_or("no main window")?.close().map_err(|e| e.to_string())
}

fn lock(g: &CloseGuard) -> std::sync::MutexGuard<'_, Guard> {
    g.0.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_only_when_there_is_something_to_lose_and_never_locks_the_window() {
        let t = Instant::now();
        let mut g = Guard::default();
        assert!(g.may_close(t), "nothing to lose");
        g.ask = true;
        assert!(!g.may_close(t));
        assert!(!g.may_close(t + Duration::from_secs(1)), "an impatient second click still waits for the question");
        assert!(g.may_close(t + Duration::from_secs(3)), "the UI never answered");
        g.unanswered = None; // it did answer: the question is on screen
        assert!(!g.may_close(t + Duration::from_secs(9)));
    }
}
