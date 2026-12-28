// Full screen: on with F11 or the button in the top bar, off with Esc only.
//
// Esc has other jobs, and those always come first (decisions.ts, escLeavesFullScreen): it closes
// what is open, and in Run it is Stop all, and Panic when pressed twice. So in Run it only leaves
// full screen in silence. In Dumbo mode it never does: a helper's Esc must not change the screen.

import { create } from "zustand";
import { useEngine } from "../engineStore";
import { useSettings } from "../settingsStore";
import { useDoc } from "../store";
import { toast, useUi } from "../uiStore";
import { tr } from "../i18n";
import { escLeavesFullScreen } from "./decisions";
import { call, isTauri } from "./tauri";

export const useFullScreen = create<{ on: boolean }>(() => ({ on: false }));

async function apply(on: boolean) {
  try {
    if (isTauri) await call("window_fullscreen", { on });
    else if (on) await document.documentElement.requestFullscreen();
    else if (document.fullscreenElement) await document.exitFullscreen();
    useFullScreen.setState({ on });
  } catch (e) {
    toast(tr("m.full.failed", { e: String(e) }));
  }
}

/** The button and F11. Already on: only say how to leave. */
export async function enterFullScreen() {
  if (!useFullScreen.getState().on) await apply(true);
  if (useFullScreen.getState().on) toast(tr(useDoc.getState().mode === "run" ? "m.full.onRun" : "m.full.on"));
}

// A browser leaves full screen by itself on Esc.
if (typeof document !== "undefined" && !isTauri) {
  document.addEventListener("fullscreenchange", () => useFullScreen.setState({ on: !!document.fullscreenElement }));
}

let lastEsc = -Infinity;

/** Every Esc press, before anything else handles it (called by emergencyKeys.ts). Never swallows the key. */
export function escForFullScreen(e: KeyboardEvent, overlayOpen: boolean) {
  const now = performance.now();
  const sinceLastEsc = now - lastEsc;
  lastEsc = now;
  if (!useFullScreen.getState().on) return;
  const doc = useDoc.getState();
  const st = useEngine.getState().state;
  const leave = escLeavesFullScreen({
    dumbo: useSettings.getState().ui.dumbo,
    run: doc.mode === "run",
    sounding: !!st && (st.running.length > 0 || st.pending.length > 0),
    sinceLastEsc,
    // Something else this Esc is for: a window, a menu, the cue editor, a text field, a multi-selection.
    busy:
      overlayOpen || !!useUi.getState().editorCueId || !!document.querySelector(".scrim") ||
      !!(e.target as HTMLElement | null)?.closest?.("input:not([type=range]):not([type=checkbox]), textarea, select") ||
      (doc.mode === "build" && doc.buildTab === "cues" && doc.selection.length > 1),
  });
  if (leave) void apply(false);
}
