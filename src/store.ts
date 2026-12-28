// The editor's state: the show document, undo/redo, selection, mode and theme.
// Live engine state (30 updates a second) lives in engineStore.ts so it doesn't
// re-render the editor.

import { create } from "zustand";
import type { Cue, Loudness, Show } from "./types";
import { allCues, fillNumbers, newShow, renumber } from "./types";
import { rangeIds } from "./lib/showOps";
import { absolutePath, dirname } from "./lib/paths";

/** "background": the Background / AUDAC screen (no cues, no GO). Not a step of the show. */
export type Mode = "build" | "preflight" | "run" | "background";
export type ThemePref = "auto" | "oled" | "light";
export type FileDisplay = "name" | "path";
/** What the middle of Build shows: the cue list or the pads grid (the media sidebar sits beside both). */
export type BuildTab = "cues" | "pads";

/** Per-cue analysis progress. Not part of the document (not saved, not undoable). */
export type AnalysisStatus =
  | { state: "busy" }
  | { state: "converting" }
  /** `unsupported` = our decoder can't play this format (opus/webm): offer "Convert to M4A". */
  | { state: "error"; message: string; unsupported?: boolean; /** Which file, from when (see fileKey in fileActions.ts). */ of?: string };

const HISTORY_CAP = 100;
/** Edits with the same coalesce key this close together become one undo step (typing, dragging a slider). */
const COALESCE_MS = 1200;

export interface EditOpts {
  /** Edits with the same key in quick succession share one undo step. */
  coalesce?: string;
  /** Run is locked; only Make next passes this. */
  allowInRun?: boolean;
}

interface DocState {
  show: Show;
  /** The show as it was last saved/opened. dirty = show !== savedShow. */
  savedShow: Show;
  path: string | null;
  /** Counts up with every show that is opened: an answer that arrives late can tell it's about another show. */
  session: number;
  /** Files were measured since the last save. Not "unsaved changes", but the autosave writes it. */
  measured: boolean;
  past: Show[];
  future: Show[];
  lastEdit: { key: string; at: number } | null;

  selection: string[];
  /** The cue the inspector shows: the one clicked last. */
  primary: string | null;

  mode: Mode;
  themePref: ThemePref;
  fileDisplay: FileDisplay;
  collapsed: Record<string, boolean>;
  analysis: Record<string, AnalysisStatus>;
  /** Preflight's manual tick boxes; reset when a show is opened. */
  manualChecks: Record<string, boolean>;
  buildTab: BuildTab;
  /** The pad the inspector shows when buildTab is "pads". */
  selectedPad: string | null;

  edit: (fn: (s: Show) => Show, opts?: EditOpts) => void;
  undo: () => void;
  redo: () => void;
  loadShow: (show: Show, path: string | null) => void;
  /** show_save is done: `saved` is what it made of `sent`, the show we gave it in that `session`. */
  adoptSaved: (saved: Show, path: string, sent: Show, session: number) => void;
  /** A file was measured: every cue that uses it gets the result, in the undo steps too. */
  mergeLoudness: (file: string, loudness: Loudness) => void;
  setAnalysis: (cueId: string, status: AnalysisStatus | null) => void;

  select: (id: string, how?: { ctrl?: boolean; shift?: boolean }) => void;
  setSelection: (ids: string[]) => void;

  setMode: (m: Mode) => void;
  cycleTheme: () => void;
  toggleFileDisplay: () => void;
  setCollapsed: (sectionId: string, collapsed: boolean) => void;
  setAllCollapsed: (collapsed: boolean) => void;
  setManualCheck: (key: string, on: boolean) => void;
  setBuildTab: (t: BuildTab) => void;
  selectPad: (padId: string | null) => void;
}

function loadThemePref(): ThemePref {
  try {
    const v = localStorage.getItem("cueplay.theme");
    if (v === "auto" || v === "oled" || v === "light") return v;
  } catch {
    // Storage blocked: fall back to auto.
  }
  return "auto";
}

/** The show with `fix` applied to every cue and pad cue. Whatever `fix` returns unchanged stays the same object. */
function mapCues(show: Show, fix: (c: Cue) => Cue): Show {
  let changed = false;
  const one = (c: Cue) => {
    const next = fix(c);
    if (next !== c) changed = true;
    return next;
  };
  const sections = show.sections.map((sec) => {
    const cues = sec.cues.map(one);
    return cues.some((c, i) => c !== sec.cues[i]) ? { ...sec, cues } : sec;
  });
  const pads = (show.pads ?? []).map((p) => {
    const cue = one(p.cue);
    return cue !== p.cue ? { ...p, cue } : p;
  });
  return changed ? { ...show, sections, pads } : show;
}

/**
 * Change cues in the open show, the saved one and every undo/redo step. For facts about FILES (where
 * a file is now, how loud it is), which stay true when you undo. So `fix` must look at the cue's
 * file, not at its id: an older step of the same cue may use another recording.
 */
function mapEverywhere(s: DocState, fix: (c: Cue) => Cue): Pick<DocState, "show" | "savedShow" | "past" | "future"> {
  // One step is often in several places (the saved show is usually in the history too): do it once,
  // so "is this the saved version?" keeps working.
  const done = new Map<Show, Show>();
  const map = (show: Show) => {
    if (!done.has(show)) done.set(show, mapCues(show, fix));
    return done.get(show)!;
  };
  return { show: map(s.show), savedShow: map(s.savedShow), past: s.past.map(map), future: s.future.map(map) };
}

/** After undo/redo: only cues and pads that exist in that step can still be selected. */
function reselect(s: DocState, show: Show): Pick<DocState, "selection" | "primary" | "selectedPad"> {
  const ids = new Set(allCues(show).map((c) => c.id));
  const selection = s.selection.filter((id) => ids.has(id));
  return {
    selection,
    primary: s.primary && ids.has(s.primary) ? s.primary : selection[selection.length - 1] ?? null,
    selectedPad: show.pads.some((p) => p.id === s.selectedPad) ? s.selectedPad : null,
  };
}

const initial = renumber(newShow());

export const useDoc = create<DocState>((set, get) => ({
  show: initial,
  savedShow: initial,
  path: null,
  session: 0,
  measured: false,
  past: [],
  future: [],
  lastEdit: null,
  selection: [],
  primary: null,
  mode: "build",
  themePref: loadThemePref(),
  fileDisplay: "name",
  collapsed: {},
  analysis: {},
  manualChecks: {},
  buildTab: "cues",
  selectedPad: null,

  edit: (fn, opts = {}) => {
    const s = get();
    const coalesceKey = opts.coalesce;
    if (s.mode === "run" && !opts.allowInRun) {
      // Run is locked. The only document change allowed there is Make next.
      console.warn("[cueplay] edit ignored: Run mode is locked");
      return;
    }
    // Numbers are the operator's: only new (empty) numbers are filled in. "Renumber all" is explicit.
    const next = fillNumbers(fn(s.show));
    if (next === s.show) return;
    const now = Date.now();
    const merge = !!coalesceKey && s.lastEdit?.key === coalesceKey && now - s.lastEdit.at < COALESCE_MS;
    set({
      show: next,
      past: merge ? s.past : [...s.past, s.show].slice(-HISTORY_CAP),
      future: [],
      lastEdit: coalesceKey ? { key: coalesceKey, at: now } : null,
    });
  },

  undo: () => {
    const s = get();
    if (s.mode === "run" || !s.past.length) return;
    const show = s.past[s.past.length - 1];
    set({ show, past: s.past.slice(0, -1), future: [s.show, ...s.future], lastEdit: null, ...reselect(s, show) });
  },

  redo: () => {
    const s = get();
    if (s.mode === "run" || !s.future.length) return;
    const show = s.future[0];
    set({ show, future: s.future.slice(1), past: [...s.past, s.show], lastEdit: null, ...reselect(s, show) });
  },

  loadShow: (show, path) => {
    // Older show files have no pads list yet.
    const clean = fillNumbers({ ...show, pads: show.pads ?? [] });
    set({ show: clean, savedShow: clean, path, session: get().session + 1, measured: false, past: [], future: [], lastEdit: null, selection: [], primary: null, selectedPad: null, analysis: {}, collapsed: {}, manualChecks: {} });
  },

  // Saving copies sound into the show's media folder, so files have a new path afterwards. The undo
  // steps get those paths too. A file that wasn't in the saved show (a recording you replaced) stays
  // where it is; when the show moved to another folder, that is still the old folder.
  adoptSaved: (saved, path, sent, session) => {
    const s = get();
    if (s.session !== session) return; // another show was opened meanwhile
    const cuesOf = (show: Show) => new Map([...allCues(show), ...(show.pads ?? []).map((p) => p.cue)].map((c) => [c.id, c]));
    const after = cuesOf(saved);
    const moved = new Map<string, string>();
    for (const [id, was] of cuesOf(sent)) {
      const now = after.get(id);
      if (now) moved.set(was.file, now.file);
      if (now?.swappedFrom && was.swappedFrom) moved.set(was.swappedFrom, now.swappedFrom);
    }
    const otherFolder = dirname(path) !== dirname(s.path);
    const where = (file: string) => moved.get(file) ?? (otherFolder && file ? absolutePath(file, s.path) : file);
    const fix = (c: Cue): Cue => {
      const file = where(c.file);
      const swappedFrom = c.swappedFrom && where(c.swappedFrom);
      return file === c.file && swappedFrom === c.swappedFrom ? c : { ...c, file, swappedFrom };
    };
    // What is on disk now is `sent`. If the show was edited during the save, it stays "not saved".
    set({ ...mapEverywhere({ ...s, savedShow: sent }, fix), path, measured: s.measured && s.show !== sent });
  },

  mergeLoudness: (file, loudness) => {
    const same = (l: Loudness | null) =>
      !!l && l.lufs === loudness.lufs && l.truePeakDb === loudness.truePeakDb && l.lra === loudness.lra && l.duration === loudness.duration && l.fileMs === loudness.fileMs;
    set((s) => {
      const next = mapEverywhere(s, (c) => (c.file === file && !same(c.loudness) ? { ...c, loudness } : c));
      return { ...next, measured: s.measured || next.show !== s.show };
    });
  },

  setAnalysis: (cueId, status) =>
    set((s) => {
      const analysis = { ...s.analysis };
      if (status) analysis[cueId] = status;
      else delete analysis[cueId];
      return { analysis };
    }),

  select: (id, how = {}) => {
    const s = get();
    if (how.shift && s.primary) {
      set({ selection: rangeIds(s.show, s.primary, id), primary: id });
    } else if (how.ctrl) {
      const has = s.selection.includes(id);
      const selection = has ? s.selection.filter((x) => x !== id) : [...s.selection, id];
      set({ selection, primary: has ? selection[selection.length - 1] ?? null : id });
    } else {
      set({ selection: [id], primary: id });
    }
  },

  setSelection: (ids) => set({ selection: ids, primary: ids[ids.length - 1] ?? null }),

  setMode: (mode) => set({ mode }),

  cycleTheme: () => {
    const order: ThemePref[] = ["auto", "oled", "light"];
    const themePref = order[(order.indexOf(get().themePref) + 1) % order.length];
    try {
      localStorage.setItem("cueplay.theme", themePref);
    } catch {
      // Not saved; the choice still applies until the app closes.
    }
    set({ themePref });
  },

  toggleFileDisplay: () => set((s) => ({ fileDisplay: s.fileDisplay === "name" ? "path" : "name" })),
  setCollapsed: (id, collapsed) => set((s) => ({ collapsed: { ...s.collapsed, [id]: collapsed } })),
  setAllCollapsed: (collapsed) =>
    set((s) => ({ collapsed: Object.fromEntries(s.show.sections.map((sec) => [sec.id, collapsed])) })),
  setManualCheck: (key, on) => set((s) => ({ manualChecks: { ...s.manualChecks, [key]: on } })),
  setBuildTab: (buildTab) => set({ buildTab }),
  selectPad: (selectedPad) => set({ selectedPad }),
}));

/** True when the show has changes that are not saved yet. */
export const useDirty = () => useDoc((s) => s.show !== s.savedShow);

/** The theme actually shown: auto = light while editing, OLED black in Run. */
export function effectiveTheme(pref: ThemePref, mode: Mode): "oled" | "light" {
  if (pref !== "auto") return pref;
  return mode === "run" ? "oled" : "light";
}
