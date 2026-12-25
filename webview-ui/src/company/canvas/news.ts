/** news: what to tell a user who is looking elsewhere, and telling it. */

import { useEffect, useRef } from 'react';

import type { Orchestra } from '../../../../core/src/orchestra.js';

const ENDED = { done: 'đã xong', failed: 'bị lỗi' } as const;

/** One line for each child that was still going and no longer is. */
export function finished(before: readonly Orchestra[], now: readonly Orchestra[]): string[] {
  return now.flatMap((conductor) => {
    const was = before.find((one) => one.id === conductor.id)?.jobs ?? [];
    return conductor.jobs.flatMap((job) => {
      const old = was.find((one) => one.id === job.id)?.state;
      const going = old === 'run' || old === 'ask' || old === 'wait';
      if (!going || (job.state !== 'done' && job.state !== 'failed')) return [];
      return [`${conductor.name}: ${job.title} ${ENDED[job.state]}`];
    });
  });
}

/** Chrome on Android grants notices and then refuses to build one: that is not the page's end. */
export function tell(line: string): void {
  try {
    new Notification(line);
  } catch {
    // No notice on this browser; the card still says it.
  }
}

/** Tells them as the browser's own notices, while the page is out of sight. */
export function useNews(orchestras: readonly Orchestra[], on: boolean): void {
  const before = useRef(orchestras);
  useEffect(() => {
    const lines = on ? finished(before.current, orchestras) : [];
    before.current = orchestras;
    if (typeof Notification === 'undefined' || Notification.permission !== 'granted') return;
    if (document.visibilityState === 'visible') return;
    for (const line of lines) tell(line);
  }, [orchestras, on]);
}

/** Asks the browser once; false where it says no or has no notices. */
export async function allowNotices(): Promise<boolean> {
  if (typeof Notification === 'undefined') return false;
  if (Notification.permission === 'granted') return true;
  return (await Notification.requestPermission()) === 'granted';
}
