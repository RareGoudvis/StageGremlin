// GO must play what the screen shows, also right after a change. (Release review, Dec 2026.)

import { beforeEach, expect, it, vi } from "vitest";
import { useDoc } from "../store";
import { newCue, newShow, type Show } from "../types";
import { updateAnyCue } from "./showOps";
import { flushShowToEngine } from "./engineSync";
import { firePad, go, panic } from "./runActions";

const call = vi.hoisted(() => vi.fn());
vi.mock("./tauri", () => ({ isTauri: true, call, on: vi.fn(), dirname: () => null }));
vi.mock("./media", () => ({ startMediaChecks: vi.fn() }));

const doc = () => useDoc.getState();
const swapTo = (file: string) => doc().edit((s) => updateAnyCue(s, "a", { file }), { allowInRun: true });
const cmds = () => call.mock.calls.map(([c]) => c as string).filter((c) => c !== "engine_stop_all");
const fileIn = (s: Show) => s.sections[0].cues[0].file;

beforeEach(async () => {
  call.mockReset().mockResolvedValue("fired");
  const s = newShow();
  s.sections[0].cues = [newCue({ id: "a", file: "old.wav" })];
  doc().loadShow(s, null);
  doc().setMode("run");
  await flushShowToEngine();
  call.mockClear();
});

it("an immediate GO after a swap plays the new file, however slowly the engine takes it", async () => {
  let has = "";
  let fired = "";
  call.mockImplementation(async (cmd: string, a: { show: Show }) => {
    if (cmd === "engine_set_show") { await new Promise((r) => setTimeout(r, 20)); has = fileIn(a.show); }
    if (cmd === "engine_go") { fired = has; return "fired"; }
  });
  swapTo("one.wav");
  void flushShowToEngine();
  swapTo("two.wav");
  await go();
  expect(fired).toBe("two.wav");
});

it("GO goes straight out when the engine is up to date", async () => {
  await go();
  expect(cmds()).toEqual(["engine_go"]);
});

it("a change the engine refused is sent again, and GO never does nothing", async () => {
  swapTo("new.wav");
  call.mockRejectedValueOnce(new Error("no"));
  expect(await flushShowToEngine()).toBe(false);
  expect(await flushShowToEngine()).toBe(true);
  swapTo("newer.wav");
  call.mockRejectedValueOnce(new Error("no")).mockRejectedValueOnce(new Error("no"));
  await go();
  expect(cmds().slice(-3)).toEqual(["engine_set_show", "engine_set_show", "engine_go"]);
});

it("Panic goes out at once, and a GO or pad that was still waiting doesn't start after it", async () => {
  let taken!: () => void;
  call.mockImplementation((cmd: string) => (cmd === "engine_set_show" ? new Promise<void>((r) => (taken = r)) : Promise.resolve("fired")));
  swapTo("new.wav");
  const going = go();
  firePad("p");
  panic();
  expect(cmds()).toEqual(["engine_set_show", "engine_panic"]);
  taken();
  await going;
  await new Promise((r) => setTimeout(r));
  expect(cmds()).toEqual(["engine_set_show", "engine_panic"]);
});
