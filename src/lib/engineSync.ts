// Keeps the engine's copy of the show in step with the editor, and feeds engine
// events into engineStore. Started once from main.tsx.

import { useDoc } from "../store";
import { useEngine } from "../engineStore";
import { call, dirname, on } from "./tauri";
import { usePreview } from "./preview";
import { useTools } from "./tools";
import { useYt } from "./youtube";
import { checkFiles, startMediaChecks, useMedia } from "./media";
import { tellRescue } from "./bgRescue";

const DEBOUNCE_MS = 150;
let timer: ReturnType<typeof setTimeout> | undefined;

/** The show and folder the engine told us it has. Only then is it "sent". */
let known: { show: unknown; path: string | null } | null = null;
let sending: Promise<boolean> | null = null;

function upToDate(): boolean {
  const { show, path } = useDoc.getState();
  return !!known && known.show === show && known.path === path;
}

async function send(): Promise<boolean> {
  const { show, path } = useDoc.getState();
  try {
    await call("engine_set_show", { show, baseDir: dirname(path) });
    known = { show, path };
    return true;
  } catch (e) {
    useEngine.getState().setError(String(e));
    return false;
  }
}

/**
 * Make sure the engine has the show as it is now (GO right after a swap must play the new file).
 * False = it didn't take it; calling this again tries again.
 */
export async function flushShowToEngine(): Promise<boolean> {
  clearTimeout(timer);
  timer = undefined;
  // One at a time, so an older version can never arrive last.
  while (sending || !upToDate()) {
    if (sending) {
      await sending;
      continue;
    }
    sending = send().finally(() => (sending = null));
    if (!(await sending)) return false;
  }
  return true;
}

export function startEngineSync() {
  // After every document change, wait ~150 ms of quiet, then send the whole show.
  useDoc.subscribe((s, prev) => {
    if (s.show === prev.show && s.path === prev.path) return;
    clearTimeout(timer);
    timer = setTimeout(() => void flushShowToEngine(), DEBOUNCE_MS);
  });
  void flushShowToEngine();

  const engine = useEngine.getState();
  void on("engine://state", (st) => engine.receive(st));
  void on("engine://error", (e) => engine.setError(e));
  void on("engine://output", (o) => engine.setOutput(o));
  void on("preview://state", (p) => usePreview.getState().set(p));
  void on("yt://install", (p) => useTools.getState().onProgress(p));
  void on("yt://progress", (p) => useYt.getState().onProgress(p));
  void on("media://changed", (m) => {
    useMedia.getState().onChanged(m.path, m.kind);
    void checkFiles();
  });
  void on("bg://rescue", tellRescue);
  startMediaChecks();
  // The first engine://output event may fire before we listen, so also ask once.
  call("audio_output_status").then(engine.setOutput, (e) => console.warn("[cueplay] audio_output_status", e));
}
