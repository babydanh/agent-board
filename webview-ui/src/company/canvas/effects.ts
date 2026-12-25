/**
 * The things that fly over the canvas: a package to a machine, a finished child's dot to the merge,
 * an envelope with what it says. Made and removed here; React never sees them.
 */

import { gsap } from 'gsap';
import { type RefObject, useEffect, useRef } from 'react';

import type { Orchestra } from '../../../../core/src/orchestra.js';
import { arc, type CanvasEvent, canvasEvents } from './events.js';
import { quiet } from './motion.js';

interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

const FLY_SECONDS = 0.9;
const BUBBLE_MS = 3200;

const middle = (box: Box) => ({ x: box.x + box.width / 2, y: box.y + box.height / 2 });

function thing(world: Element, className: string): HTMLDivElement {
  const node = document.createElement('div');
  node.className = className;
  node.setAttribute('aria-hidden', 'true');
  world.append(node);
  return node;
}

/** The cards are measured in the world the camera moves and scales: what flies lives there too. */
export const stageOf = (root: Element): Element => root.querySelector('.world') ?? root;

/** Text from a child is data: it is only ever set as text. */
function bubble(world: Element, title: string, text: string, at: Box) {
  const node = thing(world, 'cv-bubble');
  const who = document.createElement('b');
  who.textContent = title;
  node.append(who, text);
  node.style.transform = `translate(${at.x + at.width / 2}px, ${at.y + at.height - 8}px)`;
  return node;
}

/** One event on its way; returns how to take all of it away at once. */
function play(
  world: Element,
  event: CanvasEvent,
  from: Box,
  to: Box,
  over: (stop: () => void) => void,
): () => void {
  const flyer = thing(world, `cv-flyer cv-flyer--${event.kind}`);
  const run = { t: 0 };
  const place = () => {
    const at = arc(middle(from), middle(to), run.t);
    flyer.style.transform = `translate(${at.x}px, ${at.y}px)`;
  };
  place();
  const tween = gsap.to(run, {
    t: 1,
    duration: FLY_SECONDS,
    ease: 'power1.inOut',
    onUpdate: place,
    onComplete: () => {
      flyer.remove();
      if (!said) over(stop);
    },
  });
  const said = event.kind === 'letter' ? bubble(world, event.title, event.text, from) : null;
  // The bubble outlives the flight: a letter is over when its bubble goes.
  const timer = said
    ? window.setTimeout(() => {
        said.remove();
        over(stop);
      }, BUBBLE_MS)
    : undefined;
  const stop = () => {
    tween.kill();
    window.clearTimeout(timer);
    flyer.remove();
    said?.remove();
  };
  return stop;
}

/** Shows what changed in the conductors since the last picture, between their cards. */
export function useEffectsOf(
  world: RefObject<HTMLElement | null>,
  places: ReadonlyMap<string, Box>,
  orchestras: readonly Orchestra[],
) {
  const last = useRef<readonly Orchestra[] | undefined>(undefined);
  const playing = useRef(new Set<() => void>());
  useEffect(() => {
    const events = canvasEvents(last.current, orchestras);
    last.current = orchestras;
    if (!world.current || quiet()) return;
    for (const event of events) {
      const from = places.get(event.from);
      const to = places.get(event.to);
      if (!from || !to) continue;
      const over = (stop: () => void) => playing.current.delete(stop);
      playing.current.add(play(stageOf(world.current), event, from, to, over));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only a new picture of the conductors says something happened
  }, [orchestras]);
  useEffect(() => {
    const all = playing.current;
    return () => all.forEach((stop) => stop());
  }, []);
}
