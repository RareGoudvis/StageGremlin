// Show-length sums shared by the progress bar, the section rail and up next.

import type { Cue, RunningInfo, Show } from "../types";
import { goQueue, passLen } from "../types";

/** How long a cue keeps the show busy: one pass × play count (a loop counts as one pass). */
export function cueRunLen(c: Cue): number {
  return passLen(c) * Math.max(1, c.playCount);
}

/**
 * When each GO cue starts, for the printed sheet, if every GO comes right after the cue before it.
 * `plan`: rehearsed lengths. `open`: a loop or vamp comes first, so it is at least this.
 */
export function startEstimates(show: Show, plan: Record<string, number> | null): { starts: Map<string, { at: number; open: boolean }>; total: number } {
  const starts = new Map<string, { at: number; open: boolean }>();
  let clock = 0;
  let open = false;
  let total = 0;
  for (const c of goQueue(show)) {
    clock += c.preWait;
    starts.set(c.id, { at: clock, open });
    const planned = plan?.[c.id];
    const end = clock + (planned ?? cueRunLen(c));
    total = Math.max(total, end);
    // "Start the next one N s after this one starts" doesn't wait for the end.
    if (c.follow.kind === "afterStart") clock += Math.max(0, c.follow.delay);
    else {
      clock = end;
      open ||= planned === undefined && (c.playCount === 0 || !!c.vamp?.on);
    }
  }
  return { starts, total };
}

/** Running show cues (pads are not part of the show order, they light up in the dock). */
export function showRunning(running: RunningInfo[] | undefined): RunningInfo[] {
  return (running ?? []).filter((r) => !r.padId);
}

/** The cue the now-playing card follows: the most recent running cue that is not attached or stopping. */
export function mainRunning(running: RunningInfo[] | undefined): RunningInfo | null {
  const cues = showRunning(running);
  if (!cues.length) return null;
  const main = cues.filter((r) => !r.attached && !r.stopping);
  return main[main.length - 1] ?? cues[cues.length - 1];
}
