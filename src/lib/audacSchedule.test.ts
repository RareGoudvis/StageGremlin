// Scheduled times that follow each other or overlap. (Release review, Dec 2026.)

import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useAudacSchedule, useScheduleRunning } from "./audacSchedule";
import { musicOwner, withOwnZones } from "./scheduleOwners";
import { useSettings, type ScheduleEntry } from "../settingsStore";

const hw = vi.hoisted(() => ({
  getState: vi.fn(async () => ({ status: "connected", known: true })),
  setInput: vi.fn(), setVolume: vi.fn(), setMute: vi.fn(), disconnect: vi.fn(),
}));
const bg = vi.hoisted(() => ({
  open: vi.fn(async () => {}), command: vi.fn(async () => {}), setFader: vi.fn(async () => {}), getState: vi.fn(async () => ({ players: [] })),
}));
vi.mock("./audac", () => ({ audac: hw, audacConnectSaved: vi.fn() }));
vi.mock("./scheduleLog", () => ({ setProblem: vi.fn(), slog: vi.fn() }));
vi.mock("./tauri", () => ({ isTauri: false, call: vi.fn(async () => undefined) }));
vi.mock("./streambox", () => ({}));
vi.mock("../components/background/useBackground", () => ({ bg }));
vi.mock("react", async (original) => ({ ...(await original<typeof import("react")>()), useEffect: (fn: () => void) => fn() }));

const time = (id: string, from: string, to: string, more: Partial<ScheduleEntry> = {}): ScheduleEntry =>
  ({ id, name: id, days: [1], on: true, from, to, zones: [1], volume: 24, input: 1, music: { source: "", link: "" }, ...more }) as ScheduleEntry;
const ids = () => useScheduleRunning.getState().running.map((e) => e.id);
const minutes = (n: number) => vi.advanceTimersByTimeAsync(n * 60_000);

/** Start the schedule on a Monday at 10:00:55. */
async function run(schedule: ScheduleEntry[]) {
  const ui = useSettings.getState().ui;
  useSettings.setState({ ui: { ...ui, audac: { ...ui.audac, demo: true, scheduleAfter: "release", schedule } } });
  vi.setSystemTime(new Date(2026, 11, 21, 10, 0, 55));
  useAudacSchedule();
  await vi.advanceTimersByTimeAsync(1);
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("window", globalThis);
  vi.clearAllMocks();
});
afterEach(async () => {
  await minutes(60); // let every time end
  expect(ids()).toEqual([]);
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("a time that follows directly keeps the zone and the link; overlapping ones never mute each other", async () => {
  await run([time("a", "10:00", "10:01"), time("b", "10:01", "10:03"), time("c", "10:02", "10:05")]);
  expect(ids()).toEqual(["a"]);
  await vi.advanceTimersByTimeAsync(12_500);
  expect(ids()).toEqual(["b"]);
  await minutes(2);
  expect(ids()).toEqual(["c"]);
  expect(hw.disconnect).not.toHaveBeenCalled();
  expect(hw.setMute).not.toHaveBeenCalledWith(1, true);
  await minutes(3);
  expect(hw.setMute).toHaveBeenLastCalledWith(1, true);
  expect(hw.disconnect).toHaveBeenCalledTimes(1);
});

it("a short time inside a long one: its zone goes back to how the long one had it", async () => {
  await run([time("long", "10:00", "10:30", { zones: [1, 2] }), time("bell", "10:02", "10:03", { input: 5, volume: 10 })]);
  await minutes(1.5);
  expect(hw.setInput).toHaveBeenLastCalledWith(1, 5);
  hw.setInput.mockClear();
  await minutes(1);
  expect(hw.setInput.mock.calls).toEqual([[1, 1]]); // zone 2 was never touched
  expect(hw.setVolume).toHaveBeenLastCalledWith(1, 24);
  expect(hw.setMute).not.toHaveBeenCalledWith(1, true);
});

it("the music goes with the latest time, and back to the earlier one", async () => {
  const music = (link: string) => ({ music: { source: "spotify", link } }) as Partial<ScheduleEntry>;
  await run([time("lunch", "10:00", "10:30", music("L")), time("party", "10:02", "10:04", { zones: [2], ...music("P") }), time("bell", "10:06", "10:07", { zones: [3] })]);
  await minutes(2);
  await minutes(3);
  expect(bg.open.mock.calls.map((c) => (c as unknown[])[2])).toEqual(["L", "P", "L"]);
  const pauses = () => bg.command.mock.calls.filter((c) => (c as unknown[])[0] === "pause").length;
  expect(pauses()).toBe(2);
  await minutes(3); // the bell has no music: lunch plays on
  expect(pauses()).toBe(2);
});

it("the protection of a zone follows who decides about it", () => {
  const running = [time("long", "10:00", "11:00", { zones: [1, 2] }), time("bell", "10:20", "10:21", { zones: [2] })];
  expect(withOwnZones(running).map((e) => e.zones)).toEqual([[1], [2]]);
  expect(musicOwner(running)).toBeNull();
});
