// Which scheduled time is in charge when several overlap. One rule for the zones, the music and the
// protection of the zones: the time that started last (its "from") wins; when it is over, the
// earlier one gets the zone back. Pure functions, so they can be tested.

import type { ScheduleEntry } from "../settingsStore";

type Timed = Pick<ScheduleEntry, "from" | "zones">;

/** The entry in charge: the latest "from"; with the same time, the lowest in the list. */
function inCharge<E extends { from: string }>(list: E[]): E | null {
  return list.reduce<E | null>((best, e) => (!best || e.from >= best.from ? e : best), null); // "09:30" compares fine as text
}

/** zone → the running time that decides about it. */
export function zoneOwners<E extends Timed>(running: E[]): Map<number, E> {
  const zones = new Set(running.flatMap((e) => e.zones));
  return new Map([...zones].map((z) => [z, inCharge(running.filter((e) => e.zones.includes(z)))!]));
}

/** The running time whose music plays (there is one background player). */
export function musicOwner(running: ScheduleEntry[]): ScheduleEntry | null {
  return inCharge(running.filter((e) => e.music.source));
}

/** The running times, each with only the zones it is in charge of. */
export function withOwnZones<E extends Timed>(running: E[]): E[] {
  const owners = zoneOwners(running);
  return running.map((e) => ({ ...e, zones: e.zones.filter((z) => owners.get(z) === e) }));
}
