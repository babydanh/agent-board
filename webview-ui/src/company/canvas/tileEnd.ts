/** Where one is in the text of a tile, whose newest line is at the bottom. */
export interface End {
  /** Scrolled away from the newest line. */
  up: boolean;
  /** Something came since. */
  fresh: boolean;
  /** The newest line there was when one was last at the end. */
  seen?: string;
}

export const AT_END: End = { up: false, fresh: false };

/** Less than two lines away is still the end. */
const NEAR_PX = 40;

/** `scrollTop` of a reversed box: 0 at the end, below zero further up. */
export function endOf(before: End, scrollTop: number, latest?: string): End {
  const up = scrollTop < -NEAR_PX;
  const seen = up ? before.seen : latest;
  const fresh = up && seen !== latest;
  const same = up === before.up && fresh === before.fresh && seen === before.seen;
  return same ? before : { up, fresh, seen };
}
