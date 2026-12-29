/** lit: whose wires stand out. It is told to the wires alone, so that no tile is drawn again when
 * the pointer moves on. */

import {
  type FocusEvent,
  type PointerEvent,
  useCallback,
  useEffect,
  useRef,
  useState,
} from 'react';

import { litKey } from './canvasWires.js';

export function createLit() {
  let key: string | null = null;
  const told = new Set<() => void>();
  return {
    get: () => key,
    set(next: string | null) {
      if (next === key) return;
      key = next;
      told.forEach((tell) => tell());
    },
    subscribe(tell: () => void) {
      told.add(tell);
      return () => void told.delete(tell);
    },
  };
}
export type Lit = ReturnType<typeof createLit>;

const keyAt = (target: EventTarget | null) =>
  litKey((target as Element | null)?.closest<HTMLElement>('[data-key]')?.dataset.key);

/** The tile under the pointer, else the one with the keyboard, else the `chosen` one. */
export function useLit(chosen: string | undefined) {
  const [lit] = useState(createLit);
  const at = useRef<{ pointer: string | null; keyboard: string | null }>({
    pointer: null,
    keyboard: null,
  });
  const tell = useCallback(
    () => lit.set(at.current.pointer ?? at.current.keyboard ?? chosen ?? null),
    [lit, chosen],
  );
  useEffect(tell, [tell]);
  const set = (next: Partial<typeof at.current>) => {
    Object.assign(at.current, next);
    tell();
  };
  return {
    lit,
    // With a button down something is dragged, and what it passes over is not meant.
    onPointerOver: (event: PointerEvent) =>
      event.buttons === 0 && set({ pointer: keyAt(event.target) }),
    onPointerLeave: () => set({ pointer: null }),
    onFocus: (event: FocusEvent) => set({ keyboard: keyAt(event.target) }),
    onBlur: (event: FocusEvent) => set({ keyboard: keyAt(event.relatedTarget) }),
  };
}
