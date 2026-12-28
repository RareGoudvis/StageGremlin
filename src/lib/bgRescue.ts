// A background player (Spotify, …) that died by itself was reopened by the core (background/rescue.rs).
// Say so in a toast, and keep the reason in the "What happened" log (Settings › Schedule): nobody may
// have been looking, and the reason is what we need when it keeps happening.

import { SOURCES } from "../components/background/useBackground";
import { tr } from "../i18n";
import { toast } from "../uiStore";
import { slog } from "./scheduleLog";
import type { BgRescue } from "./tauri";

export function tellRescue(r: BgRescue) {
  const src = SOURCES.find((s) => s.id === r.source)?.label ?? r.source;
  const text = tr(`m.rescue.${r.state}`, { src });
  toast(text);
  const fine = r.state === "playing" || r.state === "reopened";
  slog(src, { key: "m.rescue.why", vars: { text, reason: r.reason } }, fine ? "info" : "bad", false);
}
