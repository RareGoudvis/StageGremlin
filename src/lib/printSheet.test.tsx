// The printed sheet must say what the engine will do. (Release review, Dec 2026.)

import { expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { newCue, newSection, newShow, type Cue } from "../types";
import { PrintSheet } from "../components/PrintSheet";
import { startEstimates } from "./showMath";

const state = vi.hoisted(() => ({ show: {} as ReturnType<typeof newShow>, path: null }));
vi.mock("../store", () => ({ useDoc: (select: (s: typeof state) => unknown) => select(state) }));

const secs = (n: number) => ({ loudness: { lufs: -14, truePeakDb: -1, lra: 1, duration: n } });
const show = (...sections: Cue[][]) => ({ ...newShow(), sections: sections.map((cues, i) => ({ ...newSection(`S${i}`), cues })) });

it("the follow target skips attached cues, crosses sections, and the last cue has none", () => {
  state.show = show(
    [newCue({ id: "a", number: "1", follow: { kind: "afterEnd" } }), newCue({ number: "1.1", attach: { to: "a", at: 1 }, follow: { kind: "afterEnd" } }), newCue({ number: "2", follow: { kind: "afterEnd" } })],
    [newCue({ number: "3", follow: { kind: "afterEnd" } })],
  );
  const arrows = renderToStaticMarkup(<PrintSheet />).match(/→ \S+/gu);
  expect(arrows).toEqual(["→ 2", "→ 3"]);
});

it("start times count pre-waits and overlapping follows, and say when a loop comes first", () => {
  const { starts, total } = startEstimates(show([
    newCue({ id: "a", ...secs(60), preWait: 5 }),
    newCue({ id: "b", ...secs(60), follow: { kind: "afterStart", delay: 10 } }),
    newCue({ id: "c", ...secs(30), playCount: 0 }),
    newCue({ id: "d", ...secs(10) }),
  ]), null);
  expect([...starts.entries()]).toEqual([
    ["a", { at: 5, open: false }], ["b", { at: 65, open: false }], ["c", { at: 75, open: false }], ["d", { at: 105, open: true }],
  ]);
  expect(total).toBe(125);
});
