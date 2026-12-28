// Keeps the top bar inside the window. How much room it needs depends on what is in it (a song
// title, the AUDAC button, the language, the UI size), so fixed window widths can't decide what to
// hide. Instead we try: show everything, and while the last button still sticks out, fold one step
// more. What each step hides is in styles.css ("Top bar"), least needed first.

import { useLayoutEffect, useRef } from "react";

const STEPS = 9;

function fit(bar: HTMLElement) {
  const last = bar.lastElementChild as HTMLElement | null;
  if (!last) return;
  const room = bar.clientWidth - parseFloat(getComputedStyle(bar).paddingRight);
  let fold = "";
  for (let step = 0; step <= STEPS; step++) {
    // data-fold="1 2 3": every step up to here is on.
    if (step > 0) fold += `${step} `;
    bar.dataset.fold = fold.trim();
    // Reading a position makes the browser lay out again, but nothing is painted in between: no flicker.
    if (last.offsetLeft + last.offsetWidth <= room + 1) return;
  }
}

export function useTopBarFold() {
  const ref = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    const bar = ref.current;
    if (!bar) return;
    // The window, or something in the bar, changed size. (The meter has a fixed width, so its
    // 30 updates a second never trigger this.)
    const sizes = new ResizeObserver(() => fit(bar));
    const watch = () => {
      sizes.disconnect();
      sizes.observe(bar);
      for (const child of bar.children) sizes.observe(child);
      fit(bar);
    };
    // A button came or went (background pill, AUDAC, Booth).
    const buttons = new MutationObserver(watch);
    buttons.observe(bar, { childList: true });
    watch();
    return () => {
      sizes.disconnect();
      buttons.disconnect();
    };
  }, []);
  return ref;
}
