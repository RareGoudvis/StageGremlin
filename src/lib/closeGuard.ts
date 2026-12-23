// Closing the window with unsaved changes, or in the middle of a show, asks first.
// The shell holds the close back only while we said there is something to lose
// (src-tauri/src/close_guard.rs), and lets the window close anyway if this side stops answering.

import { useDoc } from "../store";
import { ask } from "../uiStore";
import { call, isTauri, on } from "./tauri";
import { okToLeave } from "./fileActions";
import { tr } from "../i18n";

export function startCloseGuard() {
  if (!isTauri) return;
  let told: boolean | null = null;
  const tell = () => {
    const s = useDoc.getState();
    const guard = s.show !== s.savedShow || s.mode === "run";
    if (guard === told) return;
    told = guard;
    call("window_ask_before_close", { on: guard }).catch((e) => console.warn("[cueplay] window_ask_before_close", e));
  };
  useDoc.subscribe(tell);
  tell();
  void on("app://close", () => void onClose());
}

async function onClose() {
  await call("window_close_seen");
  const s = useDoc.getState();
  const ok = s.show !== s.savedShow
    ? await okToLeave("close")
    : await ask({ title: tr("b.close.runTitle"), body: tr("b.close.runBody"), confirmLabel: tr("b.close.confirm"), danger: true });
  if (ok) await call("window_close");
}
