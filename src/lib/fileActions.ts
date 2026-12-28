// File menu actions (New, Open, Save, Save as), importing audio and analysing it.
// Buttons and keyboard shortcuts both call these, so each action lives in one place.

import { useDoc } from "../store";
import { ask, choose, toast } from "../uiStore";
import type { Analysis, Cue, Pad } from "../types";
import { allCues, newCue, newId, newShow } from "../types";
import { rememberRecent } from "../settingsStore";
import { addPads, findAnyCue, freePadKey, insertCues, locate, updateAnyCue } from "./showOps";
import {
  absolutePath, basename, call, dirname, isAudioPath, isTauri, needsConversion, pickAudioFiles, pickSavePath, pickShowToOpen, stripExt,
} from "./tauri";
import { tr } from "../i18n";

const doc = () => useDoc.getState();
const isDirty = () => doc().show !== doc().savedShow;

/** Before leaving the open show: offer to save it. False = stay (cancelled, or the save failed). */
export async function okToLeave(next: "new" | "open" | "close"): Promise<boolean> {
  if (!isDirty()) return true;
  const inRun = doc().mode === "run";
  const a = await choose({
    title: tr("b.file.unsaved"),
    body: tr("b.file.unsavedBody", { name: doc().show.name || tr("m.untitled") }) + (next === "close" && inRun ? "\n" + tr("b.close.runBody") : ""),
    confirmLabel: tr("b.file.saveIt"),
    otherLabel: tr("b.file.dontSave"),
  });
  return a === "confirm" ? fileSave() : a === "other";
}

export async function fileNew() {
  if (!(await okToLeave("new"))) return;
  doc().loadShow(newShow(), null);
}

export async function fileOpen() {
  if (!(await okToLeave("open"))) return;
  const path = await pickShowToOpen();
  if (path) await openShowFile(path);
}

/** File › Open recent: open a show we already know the path of. */
export async function fileOpenRecent(path: string) {
  if (!(await okToLeave("open"))) return;
  await openShowFile(path);
}

async function openShowFile(path: string) {
  try {
    const show = await call("show_open", { path });
    if (/[\\/]backups[\\/][^\\/]*$/i.test(path)) {
      // An older version from the backups folder: open it as a show without a file, so saving asks
      // where to and never overwrites the backup itself.
      doc().loadShow(show, null);
      toast(tr("b.file.openedBackup"));
    } else {
      doc().loadShow(show, path);
      if (isTauri) rememberRecent(path);
      toast(tr("b.file.opened", { file: basename(path) }));
    }
    // Measuring what is new or changed is up to the file check, which runs for every opened show (media.ts).
  } catch (e) {
    toast(tr("b.file.openFailed", { e: String(e) }));
  }
}

/** Saves happen one after the other, each with the show as it is when its turn comes. */
let lastSave: Promise<unknown> = Promise.resolve();
let saving = 0;

function saveTo(path: string, quiet = false): Promise<boolean> {
  const { session } = doc();
  saving++;
  const mine = lastSave.then(() => writeShow(path, quiet, session)).finally(() => saving--);
  lastSave = mine;
  return mine;
}

async function writeShow(path: string, quiet: boolean, session: number): Promise<boolean> {
  // While this save waited for its turn another show was opened: that one must not land in this file.
  if (doc().session !== session) return false;
  const sent = doc().show;
  try {
    // Where the show lives now: "Save as" into another folder copies the media from there.
    const fromDir = dirname(doc().path);
    const saved = await call("show_save", { path, show: sent, fromDir });
    if (doc().session !== session) return true; // saved, but nobody is looking at that show any more
    doc().adoptSaved(saved, path, sent, session);
    if (isTauri && !quiet) rememberRecent(path);
    if (!quiet) toast(isTauri ? tr("b.file.saved", { file: basename(path) }) : tr("b.file.downloaded", { file: basename(path) }));
    return true;
  } catch (e) {
    toast(tr("b.file.saveFailed", { e: `${basename(path)}: ${e}` }));
    return false;
  }
}

export async function fileSave(): Promise<boolean> {
  const { path } = doc();
  if (!path) return fileSaveAs();
  return saveTo(path);
}

export async function fileSaveAs(): Promise<boolean> {
  const path = await pickSavePath(doc().show.name || "Show");
  return path ? saveTo(path) : false;
}

/** Called every 30 s while in Build. Only saves a show that already has a file. */
export async function autoSave() {
  // Browser mode: a save is a download, so never do it by itself.
  if (!isTauri) return;
  const { path, mode, measured } = doc();
  if (mode === "build" && path && (isDirty() || measured) && !saving) await saveTo(path, true);
}

// ---- import and analysis ----

/** `sectionId`: import at the end of that section (from its right-click menu). */
export async function importDialog(sectionId?: string) {
  const files = await pickAudioFiles();
  if (files.length) importFiles(files, sectionId);
}

/** Import audio as soundboard pads (each file becomes one pad with the next free hotkey). */
export async function importPadsDialog() {
  const files = await pickAudioFiles();
  if (files.length) importPadFiles(files);
}

export function importPadFiles(paths: string[]) {
  const audio = paths.filter(isAudioPath);
  if (!audio.length) return;
  const pads: Pad[] = [];
  for (const file of audio) {
    const hotkey = freePadKey(doc().show, pads.map((p) => p.hotkey));
    // Pads don't duck the background by default only if they're tiny; keep the cue default (duck on).
    pads.push({ id: newId(), hotkey, mode: "oneShot", cue: newCue({ name: stripExt(basename(file)), file, color: "#C6F432" }) });
  }
  doc().edit((s) => addPads(s, pads));
  doc().selectPad(pads[pads.length - 1].id);
  toast(pads.length > 1 ? tr("b.file.padsN", { n: pads.length }) : tr("b.file.pads1"));
  for (const p of pads) void analyseCue(p.cue.id);
}

/** Add cues for files that are already on disk (YouTube downloads, swaps) after `afterId`. */
export function addCuesForFiles(files: { file: string; name: string }[], afterId: string | null, sectionId?: string): Cue[] {
  const cues = files.map((f) => newCue({ name: f.name, file: f.file }));
  doc().edit((s) => insertCues(s, cues, afterId && locate(s, afterId) ? afterId : null, sectionId));
  for (const c of cues) void analyseCue(c.id);
  return cues;
}

/** The selected cue that comes last in the show: "after the selection" means after this one. */
export function lastSelected(): string | null {
  const { selection, show } = doc();
  const order = allCues(show).map((c) => c.id);
  return [...selection].sort((a, b) => order.indexOf(a) - order.indexOf(b)).pop() ?? null;
}

/**
 * New cues land after the selected cue (or at the end of the last section).
 * `sectionId`: at the end of that section instead. `afterId`: after that cue instead (the Add window's choice).
 */
export function importFiles(paths: string[], sectionId?: string, afterId?: string | null) {
  const audio = paths.filter(isAudioPath);
  const skipped = paths.length - audio.length;
  if (!audio.length) {
    if (skipped) toast(tr("b.file.notAudio"));
    return;
  }
  const cues: Cue[] = audio.map((file) => newCue({ name: stripExt(basename(file)), file }));
  const after = sectionId ? null : afterId !== undefined ? afterId : lastSelected();
  doc().edit((s) => insertCues(s, cues, after && locate(s, after) ? after : null, sectionId));
  doc().setSelection(cues.map((c) => c.id));
  const n = cues.length;
  if (skipped) toast(n > 1 ? tr("b.file.impNSkipped", { n, k: skipped }) : tr("b.file.imp1Skipped", { k: skipped }));
  else toast(n > 1 ? tr("b.file.impN", { n }) : tr("b.file.imp1"));
  for (const c of cues) void analyseCue(c.id);
}

// Waveforms are big; keep them in memory per file (its full path) rather than in the document.
const waveforms = new Map<string, number[]>();
const waveListeners = new Set<() => void>();

const fullPath = (file: string) => absolutePath(file, doc().path);

export function getWaveform(file: string): number[] | undefined {
  return waveforms.get(fullPath(file));
}

export function onWaveformsChanged(cb: () => void): () => void {
  waveListeners.add(cb);
  return () => waveListeners.delete(cb);
}

/** At most this many files are decoded at once, so opening a big show doesn't choke the laptop. */
const AT_ONCE = 3;
let decoding = 0;
const queued: (() => void)[] = [];

async function whenFree<T>(job: () => Promise<T>): Promise<T> {
  if (decoding >= AT_ONCE) await new Promise<void>((r) => queued.push(r)); // takes over the place of a finished one
  else decoding++;
  try {
    return await job();
  } finally {
    const next = queued.shift();
    if (next) next();
    else decoding--;
  }
}

const inFlight = new Map<string, Promise<Analysis>>();

/** A file as it was at a moment: its full path and when it was last changed (null = not looked up). */
export const fileKey = (path: string, changed: number | null) => `${path}|${changed ?? ""}`;

/** Analyse one file (once, however many cues use it). The Rust side caches results too. */
function analyseFile(path: string, key: string): Promise<Analysis> {
  let p = inFlight.get(key);
  if (!p) {
    p = whenFree(() => call("analyze_file", { baseDir: null, file: path })).finally(() => inFlight.delete(key));
    inFlight.set(key, p);
  }
  return p;
}

/** The newest analysis per cue. An older one that finishes later has nothing to say any more. */
const newest = new Map<string, number>();
let analysisNr = 0;

/**
 * Measure loudness for a cue and fetch its waveform. The result is merged into
 * every undo snapshot, so it never shows up as its own undo step.
 * `changed`: the file's time on disk, when the caller knows it.
 */
export async function analyseCue(cueId: string, changed: number | null = null): Promise<void> {
  const cue = findAnyCue(doc().show, cueId);
  if (!cue?.file) return;
  const nr = ++analysisNr;
  newest.set(cueId, nr);
  const path = fullPath(cue.file);
  const of = fileKey(path, changed);
  if (needsConversion(cue.file)) {
    // Don't even try: the decoder can't read opus/webm. The UI offers "Convert to M4A".
    doc().setAnalysis(cueId, { state: "error", message: tr("b.file.cantPlayOpus"), unsupported: true, of });
    return;
  }
  doc().setAnalysis(cueId, { state: "busy" });
  let result: Analysis | null = null;
  let error = "";
  try {
    result = await analyseFile(path, of);
  } catch (e) {
    error = String(e);
  }
  if (newest.get(cueId) !== nr) return;
  const now = findAnyCue(doc().show, cueId);
  if (!now?.file) return doc().setAnalysis(cueId, null); // the cue is gone
  // The cue got another file meanwhile (undo, a save that copied it, another show): measure that one.
  if (fullPath(now.file) !== path) return analyseCue(cueId);
  if (!result) {
    // A decode failure means the format is the problem, not a missing file.
    const unsupported = /unsupported|codec|decod/i.test(error);
    doc().setAnalysis(cueId, { state: "error", message: unsupported ? tr("b.file.cantPlay", { e: error }) : error, unsupported, of });
    return;
  }
  waveforms.set(path, result.waveform);
  waveListeners.forEach((cb) => cb());
  doc().mergeLoudness(now.file, result.loudness);
  doc().setAnalysis(cueId, null);
}

// ---- where downloaded / converted files go ----

let dataDir: string | null = null;

/** The show's media/ folder when saved, otherwise <dataDir>/downloads (see ipc-wave2.md). */
export async function mediaDestDir(): Promise<string> {
  const { path } = doc();
  const dir = dirname(path);
  const sep = (path ?? "").includes("\\") ? "\\" : "/";
  if (dir) return `${dir}${sep}media`;
  if (!dataDir) dataDir = (await call("app_info")).dataDir;
  return `${dataDir}/downloads`;
}

/**
 * Convert a cue's opus/webm file to m4a with ffmpeg and point the cue at the new file.
 * Returns false when ffmpeg is missing (the caller shows the install button).
 */
export async function convertCue(cueId: string): Promise<boolean> {
  const cue = findAnyCue(doc().show, cueId);
  if (!cue) return true;
  const st = await call("yt_status");
  if (!st.ffmpeg) return false;
  doc().setAnalysis(cueId, { state: "converting" });
  try {
    const newPath = await call("media_convert", { path: fullPath(cue.file), destDir: await mediaDestDir() });
    doc().edit((s) => updateAnyCue(s, cueId, { file: newPath }), { allowInRun: true });
    toast(tr("b.file.converted", { file: basename(cue.file) }));
    await analyseCue(cueId);
  } catch (e) {
    doc().setAnalysis(cueId, { state: "error", message: tr("b.file.convertFailed", { e: String(e) }), unsupported: true });
  }
  return true;
}

/** For the inspector: get a waveform for a cue that was analysed in an earlier session. */
export function ensureWaveform(cueId: string) {
  const cue = findAnyCue(doc().show, cueId);
  if (!cue?.file || waveforms.has(fullPath(cue.file))) return;
  if (doc().analysis[cueId]) return;
  void analyseCue(cueId);
}

/** File › Export show as zip: the show file plus the sound it uses, for a USB stick or a colleague. */
export async function exportZip() {
  if (!isTauri) return toast(tr("b.file.zipDesktop"));
  // The zip is made from the saved show, so save first.
  if (!doc().path || isDirty()) {
    const ok = await ask({ title: tr("b.file.saveFirst"), body: tr("b.file.saveFirstBody"), confirmLabel: tr("b.file.saveExport") });
    if (!ok || !(await fileSave())) return;
  }
  const { save } = await import("@tauri-apps/plugin-dialog");
  const dest = await save({ defaultPath: `${doc().show.name || "Show"}.zip`, filters: [{ name: "Zip", extensions: ["zip"] }] });
  if (!dest) return;
  try {
    const leftOut = await call("show_export_zip", { showPath: doc().path!, dest });
    if (!leftOut.length) return toast(tr("b.file.exported", { file: basename(dest) }));
    const names = leftOut.slice(0, 12).map((f) => `• ${f}`).join("\n") + (leftOut.length > 12 ? "\n…" : "");
    await ask({ title: tr("b.file.exportedNot"), body: `${tr("b.file.exportedNotBody", { file: basename(dest) })}\n${names}`, confirmLabel: "OK", cancelLabel: null });
  } catch (e) {
    toast(tr("b.file.exportFailed", { e: String(e) }));
  }
}
