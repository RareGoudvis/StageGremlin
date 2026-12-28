// The show document while files are being saved and measured in the background: nothing that arrives
// late may land in the wrong show, undo a change, or call a broken file fine. (Release review, Dec 2026.)

import { beforeEach, describe, expect, it, vi } from "vitest";
import { useDoc } from "../store";
import { useUi } from "../uiStore";
import { allCues, fillNumbers, newCue, newShow, normGain, defaultSettings, type Show } from "../types";
import { canEnterRun, checkFiles, currentGate, useMedia } from "./media";
import { insertCues, updateAnyCue } from "./showOps";
import { analyseCue, autoSave, convertCue, fileOpenRecent, fileSave, okToLeave } from "./fileActions";

const ipc = vi.hoisted(() => vi.fn());
vi.mock("./tauri", async () => ({
  ...(await vi.importActual<typeof import("./paths")>("./paths")),
  call: ipc, isTauri: true, on: vi.fn(),
  isAudioPath: () => true, needsConversion: (f: string) => f.endsWith(".webm"),
  pickAudioFiles: vi.fn(), pickSavePath: vi.fn(), pickShowToOpen: vi.fn(),
}));

const doc = () => useDoc.getState();
const loudness = { lufs: -18, truePeakDb: -2, duration: 12, lra: 3, fileMs: 100 };
const show = (file = "media/a.wav", id = "c1"): Show => {
  const s = newShow();
  s.name = file;
  s.sections[0].cues = [newCue({ id, file, loudness })];
  return fillNumbers(s);
};
const cue = () => allCues(doc().show)[0];
const replace = (file: string) => doc().edit((s) => updateAnyCue(s, "c1", { file, loudness: null }));
const later = <T,>() => {
  let done!: (v: T) => void;
  return { promise: new Promise<T>((r) => (done = r)), done };
};
const flush = () => new Promise((r) => setTimeout(r));
/** What the shell answers, by command. */
const shell = (answers: Record<string, unknown>) =>
  ipc.mockImplementation(async (cmd: string, args: unknown) => {
    const a = answers[cmd];
    return typeof a === "function" ? a(args) : a;
  });

beforeEach(() => {
  ipc.mockReset().mockResolvedValue(undefined);
  doc().setMode("build");
  doc().loadShow(show(), "A/first.sg");
  useMedia.setState({ missing: {}, times: {}, checkState: "idle", checkedSignature: "" });
});

describe("saving", () => {
  const saved = (s: Show, file: string) => updateAnyCue(s, "c1", { file });

  it("keeps a file that was replaced while the save ran, and still counts it as unsaved", () => {
    const sent = doc().show;
    replace("D:/new.wav");
    doc().adoptSaved(sent, "A/first.sg", sent, doc().session);
    expect(cue().file).toBe("D:/new.wav");
    expect(doc().show).not.toBe(doc().savedShow);
  });

  it("a save that finishes after another show was opened leaves that show alone", async () => {
    const slow = later<Show>();
    const sent = doc().show;
    shell({ show_save: () => slow.promise });
    const saving = fileSave();
    await flush();
    doc().loadShow(show("media/b.wav", "other"), "B/second.sg");
    slow.done(sent);
    await saving;
    expect(doc().path).toBe("B/second.sg");
    expect(cue().file).toBe("media/b.wav");
  });

  it("two saves run one after the other; one still waiting is dropped when another show opens", async () => {
    const slow = later<Show>();
    const writes: string[] = [];
    shell({ show_save: (a: { show: Show; path: string }) => { writes.push(`${a.show.name} → ${a.path}`); return writes.length === 1 ? slow.promise : a.show; } });
    const first = fileSave();
    const second = fileSave();
    await flush();
    expect(writes).toHaveLength(1);
    const sent = doc().show;
    doc().loadShow(show("media/b.wav", "other"), "B/second.sg");
    slow.done(sent);
    await Promise.all([first, second]);
    expect(writes).toEqual(["media/a.wav → A/first.sg"]);
  });

  it("undo after saving a replacement gives the original recording back", () => {
    replace("D:/new.wav");
    const sent = doc().show;
    doc().adoptSaved(saved(sent, "media/new.wav"), "A/first.sg", sent, doc().session);
    expect(cue().file).toBe("media/new.wav");
    expect(doc().show).toBe(doc().savedShow);
    doc().undo();
    expect(cue().file).toBe("media/a.wav");
    doc().redo();
    expect(cue().file).toBe("media/new.wav");
    expect(doc().show).toBe(doc().savedShow);
  });

  it("Save as in another folder: undo still finds a file that only the old folder has", () => {
    replace("D:/new.wav");
    const sent = doc().show;
    doc().adoptSaved(saved(sent, "media/new.wav"), "C:/elsewhere/copy.sg", sent, doc().session);
    doc().undo();
    expect(cue().file).toBe("A/media/a.wav");
  });

  it("steps that have nothing to change stay the same objects", () => {
    doc().edit((s) => ({ ...s, name: "x" }));
    const { past, show: sent } = doc();
    doc().adoptSaved(structuredClone(sent), "A/first.sg", sent, doc().session);
    expect(doc().show).toBe(sent);
    expect(doc().past[0]).toBe(past[0]);
  });

  it("a large show with a full history saves without a hiccup", () => {
    const big = newShow();
    big.sections[0].cues = Array.from({ length: 250 }, (_, i) => newCue({ id: `c${i}`, file: `D:/${i}.wav` }));
    doc().loadShow(big, "A/big.sg");
    for (let i = 0; i < 100; i++) doc().edit((s) => updateAnyCue(s, `c${i}`, { name: `n${i}` }));
    const sent = doc().show;
    const out = structuredClone(sent);
    allCues(out).forEach((c, i) => (c.file = `media/${i}.wav`));
    const t = performance.now();
    doc().adoptSaved(out, "A/big.sg", sent, doc().session);
    expect(performance.now() - t).toBeLessThan(150); // was ~340 ms
    expect(allCues(doc().past[0])[7].file).toBe("media/7.wav");
  });

  it("a new measurement is no unsaved change, but the autosave writes it", async () => {
    doc().mergeLoudness("media/a.wav", { ...loudness, truePeakDb: -3 });
    expect(cue().loudness?.truePeakDb).toBe(-3);
    expect(doc().show).toBe(doc().savedShow);
    shell({ show_save: (a: { show: Show }) => a.show });
    await autoSave();
    await autoSave();
    expect(ipc.mock.calls.filter(([c]) => c === "show_save")).toHaveLength(1);
  });

  it("leaving with changes: Save saves, a failed save stays, Don't save goes, Cancel stays", async () => {
    replace("D:/new.wav");
    const leave = async (a: "confirm" | "other" | "cancel") => {
      const p = okToLeave("close");
      useUi.getState().answer(a);
      return p;
    };
    expect(await leave("cancel")).toBe(false);
    expect(await leave("other")).toBe(true);
    ipc.mockRejectedValue(new Error("disk full"));
    expect(await leave("confirm")).toBe(false);
    shell({ show_save: (a: { show: Show }) => a.show });
    expect(await leave("confirm")).toBe(true);
    expect(await okToLeave("close")).toBe(true); // nothing left to ask
  });

  it("a backup opens as a show without a file, so Save can't overwrite the backup", async () => {
    shell({ show_open: show() });
    await fileOpenRecent("A\\backups\\first-1766500000000.sg");
    expect(doc().path).toBeNull();
    await fileOpenRecent("A/first.sg");
    expect(doc().path).toBe("A/first.sg");
  });
});

describe("undo", () => {
  it("doesn't leave a cue selected that is gone", () => {
    doc().edit((s) => insertCues(s, [newCue({ id: "c2", file: "D:/2.wav" })], "c1"));
    doc().setSelection(["c1", "c2"]);
    doc().undo();
    expect([doc().selection, doc().primary]).toEqual([["c1"], "c1"]);
  });
});

describe("measuring files", () => {
  it("an old measurement that finishes last can't hide the error of the new file", async () => {
    const slow = later<unknown>();
    ipc.mockImplementationOnce(() => slow.promise).mockRejectedValueOnce(new Error("decode failed"));
    const old = analyseCue("c1");
    replace("D:/broken.wav");
    await analyseCue("c1");
    expect(doc().analysis.c1?.state).toBe("error");
    slow.done({ loudness: { ...loudness, lufs: -5 }, waveform: [] });
    await old;
    expect(doc().analysis.c1?.state).toBe("error");
    expect(cue().loudness).toBeNull();
  });

  it("a measurement belongs to the file: undo steps with another recording keep theirs", async () => {
    replace("D:/new.wav");
    shell({ analyze_file: { loudness: { ...loudness, lufs: -9 }, waveform: [] } });
    await analyseCue("c1");
    expect(cue().loudness?.lufs).toBe(-9);
    doc().undo();
    expect(cue().loudness?.lufs).toBe(-18);
  });

  it("the file changed under a running measurement (undo): the cue ends up with its own", async () => {
    replace("D:/new.wav");
    const slow = later<unknown>();
    ipc.mockImplementationOnce(() => slow.promise).mockResolvedValue({ loudness, waveform: [] });
    const run = analyseCue("c1");
    doc().undo();
    slow.done({ loudness: { ...loudness, lufs: -1 }, waveform: [] });
    await run;
    expect(cue().loudness?.lufs).toBe(-18);
    expect(doc().analysis.c1).toBeUndefined();
  });

  it("decodes at most three files at once, and all of them in the end", async () => {
    const s = newShow();
    s.sections[0].cues = Array.from({ length: 10 }, (_, i) => newCue({ id: `m${i}`, file: `D:/${i}.wav` }));
    doc().loadShow(s, null);
    let busy = 0;
    let most = 0;
    shell({ analyze_file: async () => { most = Math.max(most, ++busy); await flush(); busy--; return { loudness, waveform: [] }; } });
    await Promise.all(allCues(s).map((c) => analyseCue(c.id)));
    expect(most).toBe(3);
    expect(allCues(doc().show).every((c) => c.loudness)).toBe(true);
  });

  it("silent or too short to measure plays at its own level", () => {
    expect(normGain({ lufs: null, truePeakDb: -3, lra: 0, duration: 0.2 }, defaultSettings())).toEqual({ gainDb: 0, peakLimited: false });
  });

  it("converts a saved show's file by its full path", async () => {
    doc().loadShow(show("media/clip.webm"), "C:\\Shows\\fest.sg");
    shell({ yt_status: { ffmpeg: true }, media_convert: "C:\\Shows\\media\\clip.m4a", analyze_file: { loudness, waveform: [] } });
    await convertCue("c1");
    expect(ipc).toHaveBeenCalledWith("media_convert", expect.objectContaining({ path: "C:\\Shows\\media\\clip.webm" }));
  });
});

describe("the gate to Run", () => {
  it("opens when every file is the one that was measured", async () => {
    shell({ file_times: [100] });
    await checkFiles();
    expect(currentGate().ok).toBe(true);
    expect(ipc).not.toHaveBeenCalledWith("analyze_file", expect.anything());
  });

  it("a file replaced outside the app is measured again; a broken one blocks", async () => {
    shell({ file_times: [200], analyze_file: () => Promise.reject(new Error("decode failed")) });
    await checkFiles();
    expect(currentGate().ok).toBe(false); // still measuring
    await flush();
    expect(currentGate().ok).toBe(false); // broken
    await checkFiles();
    await flush();
    expect(ipc.mock.calls.filter(([c]) => c === "analyze_file")).toHaveLength(1); // not over and over
    shell({ file_times: [300], analyze_file: { loudness: { ...loudness, fileMs: 300 }, waveform: [] } });
    await checkFiles();
    await flush();
    expect(currentGate().ok).toBe(true);
  });

  it("missing, converting, and a check for another folder all block", async () => {
    shell({ file_times: [null] });
    await checkFiles();
    expect(currentGate().ok).toBe(false);
    shell({ file_times: [100] });
    doc().setAnalysis("c1", { state: "converting" });
    await checkFiles();
    expect(currentGate().ok).toBe(false);
    doc().setAnalysis("c1", null);
    expect(currentGate().ok).toBe(true);
    doc().loadShow(show(), "B/first.sg"); // same names, other files
    expect(canEnterRun()).toBe(false);
  });
});

it("inserting again and again between two cues never gives a number twice", () => {
  let s = show();
  s.sections[0].cues.push(newCue({ number: "2" }));
  for (let i = 0; i < 140; i++) {
    s = { ...s, sections: [{ ...s.sections[0], cues: [s.sections[0].cues[0], newCue(), ...s.sections[0].cues.slice(1)] }, ...s.sections.slice(1)] };
    s = fillNumbers(s);
  }
  const numbers = allCues(s).map((c) => c.number);
  expect(new Set(numbers).size).toBe(142);
  expect([numbers[0], numbers[141]]).toEqual(["1", "2"]);
});
