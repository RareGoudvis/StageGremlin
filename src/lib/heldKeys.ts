// Is this key press a key that is simply being held down? Windows then sends the press again and
// again, and "press Ctrl+1 twice to leave Run" would happen by leaning on it.
// Not used for GO, Stop all and Panic: those only look at the browser's own repeat flag, so a
// release we somehow missed can never block them.

const down = new Set<string>();
const heldEvents = new WeakSet<Event>();

/** Call once at start-up, before any other key listener. */
export function installHeldKeys() {
  window.addEventListener("keydown", (e) => {
    if (e.repeat || down.has(e.code)) heldEvents.add(e);
    down.add(e.code);
  }, true);
  window.addEventListener("keyup", (e) => down.delete(e.code), true);
  // Releases that happen in another window never reach us.
  window.addEventListener("blur", () => down.clear());
}

export const isHeld = (e: KeyboardEvent) => e.repeat || heldEvents.has(e);
