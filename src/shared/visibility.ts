// Does this window have the user's attention?
//
// Everything the New Tab polls — the system widget's counters, the clock, the
// wallpaper video — is wasted work while the window is minimised, on another
// desktop or behind another app. Chromium already throttles timers in a hidden
// page, but a one-second interval still wakes the renderer up, so these helpers
// stop the work entirely and refresh once when the page comes back.

import { useEffect, useRef, useState } from "react";

/** True while the page is visible. Re-renders when that changes. */
export function usePageVisible(): boolean {
  const [visible, setVisible] = useState(() => (typeof document === "undefined" ? true : !document.hidden));
  useEffect(() => {
    const update = () => setVisible(!document.hidden);
    document.addEventListener("visibilitychange", update);
    update();
    return () => document.removeEventListener("visibilitychange", update);
  }, []);
  return visible;
}

/**
 * Runs `work` now and then every `everyMs`, but only while the page is visible.
 * The callback may change between renders without restarting the schedule.
 */
export function useVisiblePoll(work: () => void | Promise<void>, everyMs: number, enabled = true): void {
  const visible = usePageVisible();
  const latest = useRef(work);
  latest.current = work;

  useEffect(() => {
    if (!enabled || !visible) return;
    let cancelled = false;
    let timer = 0;
    const run = () => {
      if (cancelled) return;
      void latest.current();
      if (!cancelled) timer = window.setTimeout(run, everyMs);
    };
    run();
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [enabled, visible, everyMs]);
}

/**
 * Marks the document while the window is hidden so CSS can stop animating.
 * Only `animation-play-state` is touched: transitions still finish, so nothing
 * is left half-faded when the window comes back.
 */
export function useHiddenAttribute(): void {
  useEffect(() => {
    const update = () => {
      document.documentElement.dataset.hidden = document.hidden ? "true" : "false";
    };
    document.addEventListener("visibilitychange", update);
    update();
    return () => document.removeEventListener("visibilitychange", update);
  }, []);
}
