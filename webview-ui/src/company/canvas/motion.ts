/**
 * Motion of the canvas. Positions come from the layout, never from the page: a card that moved
 * starts translated back to where it was, a wire is stretched to follow its two cards, a child
 * goes out from its parent and one that left goes back into it. Transform and opacity only.
 */

import { gsap } from 'gsap';
import { type RefObject, useEffect, useLayoutEffect, useRef } from 'react';

interface Point {
  x: number;
  y: number;
}
interface Ends {
  from: Point;
  to: Point;
}
interface Move {
  key: string;
  dx: number;
  dy: number;
  appears: boolean;
}
interface Leaving {
  key: string;
  into: string;
  dx: number;
  dy: number;
}

const SECONDS = 0.35;
const EASE = 'power2.out';
/** Children leave their conductor one after another, this far apart; past the last turn, at once. */
const STAGGER = 0.07;
const TURNS = 6;
export const TOTAL_SECONDS = SECONDS + TURNS * STAGGER;
const ease = gsap.parseEase(EASE);

/** Whose turn each appearing card has. */
export function turnsOf(moves: readonly Move[]): Map<string, number> {
  return new Map(moves.filter((move) => move.appears).map((move, i) => [move.key, i]));
}

/** How far a card with that turn has come, `elapsed` seconds in. */
export function progressOf(elapsed: number, turn: number): number {
  const own = (elapsed - Math.min(turn, TURNS) * STAGGER) / SECONDS;
  if (own <= 0) return 0;
  return own >= 1 ? 1 : ease(own);
}

/** More moving at once says nothing and costs frames: the rest is just shown where it ends. */
const MOTIONS_MOST = 6;

/** A place per thing in motion; `take` gives back how to free it, or null when all are busy. */
export function motionSlots(most = MOTIONS_MOST) {
  let busy = 0;
  return {
    take(): (() => void) | null {
      if (busy >= most) return null;
      busy += 1;
      let held = true;
      return () => {
        if (held) busy -= 1;
        held = false;
      };
    },
  };
}

/** Shared by the cards that move and the things that fly. */
export const slots = motionSlots();

/** Where the cards stand and which card each one hangs from. */
interface Picture {
  places: ReadonlyMap<string, Point>;
  parents: ReadonlyMap<string, string>;
}

export function motionPlan(was: Picture, now: Picture): { moves: Move[]; leaving: Leaving[] } {
  const { places: before } = was;
  const { places: after, parents } = now;
  const moves: Move[] = [];
  const leaving: Leaving[] = [];
  // The first picture is just there.
  if (before.size === 0) return { moves, leaving };
  const shift = (from: Point, to: Point) => ({ dx: from.x - to.x, dy: from.y - to.y });
  for (const [key, box] of after) {
    const old = before.get(key);
    const parent = after.get(parents.get(key) ?? '');
    if (old && (old.x !== box.x || old.y !== box.y))
      moves.push({ key, ...shift(old, box), appears: false });
    else if (!old && parent) moves.push({ key, ...shift(parent, box), appears: true });
  }
  for (const [key, at] of before) {
    const into = was.parents.get(key) ?? '';
    const parent = after.get(into);
    if (!after.has(key) && parent) leaving.push({ key, into, ...shift(parent, at) });
  }
  return { moves, leaving };
}

/** Where a wire of the layout starts and ends: its first and its last point. */
export function endsOf(path: string): Ends {
  const numbers = path.match(/-?\d+(\.\d+)?/g)?.map(Number) ?? [];
  const at = (i: number) => numbers.at(i) ?? 0;
  return { from: { x: at(0), y: at(1) }, to: { x: at(-2), y: at(-1) } };
}

/** The transform that puts the ends of a drawn wire on `now`. */
export function wireTransform(drawn: Ends, now: Ends): string {
  const axis = (a: keyof Point) => {
    const length = drawn.to[a] - drawn.from[a];
    const scale = length === 0 ? 1 : (now.to[a] - now.from[a]) / length;
    return { scale, shift: now.from[a] - drawn.from[a] * scale };
  };
  const x = axis('x');
  const y = axis('y');
  return `matrix(${x.scale} 0 0 ${y.scale} ${x.shift} ${y.shift})`;
}

export const stands = (reduced: boolean, hidden: boolean) => reduced || hidden;

export const quiet = () =>
  stands(window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false, document.hidden);

type Cards = Map<string, HTMLElement>;

/** A wire with the offsets its two cards start from. */
function wiresOf(root: Element, moves: Map<string, Move>, parents: ReadonlyMap<string, string>) {
  return Array.from(root.querySelectorAll<SVGPathElement>('path[data-wire]')).flatMap((path) => {
    const key = path.dataset.wire ?? '';
    const child = moves.get(key);
    const parent = moves.get(path.dataset.from ?? parents.get(key) ?? '');
    if (!child && !parent) return [];
    return [{ path, drawn: endsOf(path.getAttribute('d') ?? ''), child, parent }];
  });
}

/** Puts everything where it is `elapsed` seconds in; past `TOTAL_SECONDS` no style is left. */
function frame(cards: Cards, moves: Map<string, Move>, wires: ReturnType<typeof wiresOf>) {
  const turns = turnsOf([...moves.values()]);
  const leftOf = (move?: Move) => (move ? 1 - progressOf(elapsedNow, turns.get(move.key) ?? 0) : 0);
  let elapsedNow = 0;
  return (elapsed: number) => {
    elapsedNow = elapsed;
    for (const move of moves.values()) {
      const card = cards.get(move.key);
      if (!card) continue;
      const left = leftOf(move);
      card.style.transform = left ? `translate(${move.dx * left}px, ${move.dy * left}px)` : '';
      if (move.appears) card.style.opacity = left ? String(1 - left) : '';
    }
    for (const { path, drawn, child, parent } of wires) {
      const at = (point: Point, move?: Move) => {
        const left = leftOf(move);
        return { x: point.x + (move?.dx ?? 0) * left, y: point.y + (move?.dy ?? 0) * left };
      };
      const now = { from: at(drawn.from, parent), to: at(drawn.to, child) };
      const moving = leftOf(child) || leftOf(parent);
      if (moving) path.setAttribute('transform', wireTransform(drawn, now));
      else path.removeAttribute('transform');
      if (child?.appears) path.style.opacity = moving ? String(1 - leftOf(child)) : '';
    }
  };
}

/** A copy of each card that is gone travels back into its parent. */
function sendBack(cards: Cards, gone: Cards, leaving: Leaving[]) {
  return leaving.flatMap(({ key, into, dx, dy }) => {
    const card = gone.get(key);
    const world = cards.get(into)?.parentElement;
    if (!card || !world) return [];
    const ghost = card.cloneNode(true) as HTMLElement;
    ghost.removeAttribute('data-key');
    ghost.setAttribute('aria-hidden', 'true');
    ghost.inert = true;
    ghost.style.transform = '';
    world.append(ghost);
    const remove = () => ghost.remove();
    const to = { x: dx, y: dy, opacity: 0, duration: SECONDS, ease: EASE, onComplete: remove };
    return [{ tween: gsap.to(ghost, to), remove }];
  });
}

/** Moves the cards of `root` from the layout drawn last to this one; while one is `held` by the
 *  pointer they stand where they are said to. */
export function useMotion(
  root: RefObject<HTMLElement | null>,
  places: ReadonlyMap<string, Point>,
  parents: ReadonlyMap<string, string>,
  held = false,
) {
  const last = useRef<Picture & { cards: Cards }>({
    places: new Map(),
    parents: new Map(),
    cards: new Map(),
  });
  // A line of text changes the layout object but no place: that must not cut a movement short.
  const picture = Array.from(places, ([key, at]) => `${key} ${at.x} ${at.y}`).join();
  useLayoutEffect(() => {
    if (!root.current) return undefined;
    const cards: Cards = new Map(
      Array.from(
        root.current.querySelectorAll<HTMLElement>(':is(.cv-slot, .cv-frame)[data-key]'),
        (card) => [card.dataset.key ?? '', card],
      ),
    );
    const before = last.current;
    last.current = { places, parents, cards };
    if (held || quiet()) return undefined;
    const plan = motionPlan(before, { places, parents });
    const granted: (() => void)[] = [];
    const free = <T>(item: T): T[] => {
      const end = slots.take();
      if (end === null) return [];
      granted.push(end);
      return [item];
    };
    const moves = new Map(plan.moves.flatMap(free).map((move) => [move.key, move]));
    const ghosts = sendBack(cards, before.cards, plan.leaving.flatMap(free));
    const release = () => granted.forEach((end) => end());
    const draw = frame(cards, moves, wiresOf(root.current, moves, parents));
    const run = { t: 0 };
    draw(0);
    const tween = moves.size
      ? gsap.to(run, {
          t: TOTAL_SECONDS,
          duration: TOTAL_SECONDS,
          ease: 'none',
          onUpdate: () => draw(run.t),
          onComplete: release,
        })
      : null;
    // A newer layout, or leaving the page, ends this one where it was going.
    return () => {
      tween?.kill();
      release();
      draw(TOTAL_SECONDS);
      for (const ghost of ghosts) {
        ghost.tween.kill();
        ghost.remove();
      }
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `picture` says when the places changed
  }, [root, picture]);
}

const FLOW_MS = 200;
/** The dashes of a wire repeat after this much, a dash and a gap; each beat goes on by one step. */
const FLOW_ROUND = 16;
const FLOW_STEP = 2;

/**
 * Moves the dashes along the wires of what runs. By a clock: a CSS animation has the page looked
 * at sixty times a second, however few steps it has, and cost several times as much (measured).
 */
export function useFlow(world: RefObject<HTMLElement | null>): void {
  useEffect(() => {
    let at = 0;
    const timer = setInterval(() => {
      if (quiet()) return;
      at = (at + FLOW_STEP) % FLOW_ROUND;
      world.current?.querySelectorAll<SVGElement>('.cv-edge-dash').forEach((dash) => {
        dash.style.strokeDashoffset = String(-at);
      });
    }, FLOW_MS);
    return () => clearInterval(timer);
  }, [world]);
}
