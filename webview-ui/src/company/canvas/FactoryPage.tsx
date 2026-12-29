/**
 * FactoryPage: where all the work stands. What needs the user is on top, then a band of stages for
 * each project; a part opens beside it with everything that is known of it.
 */

import './factory.css';

import { gsap } from 'gsap';
import {
  type KeyboardEvent,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';

import type { Orchestra } from '../../../../core/src/orchestra.js';
import { useNow } from '../useNow.js';
import { conductorFaceId } from './canvasModel.js';
import type { DeskEntry } from './deskQueue.js';
import {
  type Band,
  bandsOf,
  detailOf,
  machinesOf,
  movedToDone,
  partKey,
  type PartRef,
  questionsOf,
  type Stage,
  stagesOf,
} from './factory.js';
import { FactoryBand } from './FactoryBand.js';
import { FactoryQuestions } from './FactoryQuestions.js';
import { JobDrawer } from './JobDrawer.js';
import { quiet } from './motion.js';
import { useRoute } from './route.js';
import type { Task } from './tasks.js';

const SLIDE_SECONDS = 0.4;

export interface FactoryPageProps {
  /** All of them, as `unplaced` gives them. */
  orchestras: readonly Orchestra[];
  /** The conductors to show as bands; all without it. Questions are never filtered. */
  only?: ReadonlySet<string>;
  /** The queue of the desk; without it questions are read from the wire and have no button. */
  entries?: readonly DeskEntry[];
  /** Why the queue of the desk does not come. */
  trouble?: string;
  /** The room the desk takes at the right while it is open. */
  beside?: number;
  /** Opens the desk at this item. */
  onAnswer?: (id: string) => void;
  /** The open part. */
  opened: PartRef | null;
  onOpenPart: (ref: PartRef | null) => void;
  /** Shows the session of who has the part; `under` is the tile it hangs from. */
  onSession: (task: Task, under: string) => void;
  readOnly: boolean;
}

const cardOf = (root: HTMLElement | null, key: string) =>
  Array.from(root?.querySelectorAll<HTMLElement>('[data-card]') ?? []).find(
    (card) => card.dataset.card === key,
  );

/** The parts that became done with the last change, each with the stage it left. */
function useArrived(bands: readonly Band[]): ReadonlyMap<string, Stage> {
  const stages = stagesOf(bands);
  const sign = JSON.stringify([...stages]);
  const [last, setLast] = useState({ sign, stages, arrived: new Map<string, Stage>() });
  if (last.sign !== sign) setLast({ sign, stages, arrived: movedToDone(last.stages, stages) });
  return last.arrived;
}

/** What became done slides over from the column it left, once. */
function useSlide(root: RefObject<HTMLElement | null>, arrived: ReadonlyMap<string, Stage>) {
  useLayoutEffect(() => {
    if (arrived.size === 0 || quiet()) return undefined;
    const tweens = [...arrived].flatMap(([key, stage]) => {
      const card = cardOf(root.current, key);
      const to = card?.closest('.cv-fx-stage');
      const from = to?.parentElement?.querySelector(`[data-stage="${stage}"]`);
      const [a, b] = [from?.getBoundingClientRect(), to?.getBoundingClientRect()];
      // A column that is empty now is not there on a narrow page.
      if (!card || !a?.width || !b) return [];
      const start = { x: a.left - b.left, y: a.top - b.top };
      const end = { x: 0, y: 0, duration: SLIDE_SECONDS, ease: 'power2.out' };
      return [gsap.fromTo(card, start, { ...end, clearProps: 'transform' })];
    });
    return () => tweens.forEach((tween) => tween.progress(1).kill());
  }, [root, arrived]);
}

/** Gives the focus back to the card when its part closes, unless something else has it by then. */
function useFocusBack(root: RefObject<HTMLElement | null>, opened: string) {
  const last = useRef('');
  useEffect(() => {
    const before = last.current;
    last.current = opened;
    const lost =
      document.activeElement === document.body || document.activeElement === root.current;
    if (opened || !before || !lost) return;
    (cardOf(root.current, before) ?? root.current)?.focus({ preventScroll: true });
  }, [root, opened]);
}

function Machines({ orchestras }: { orchestras: readonly Orchestra[] }) {
  const machines = machinesOf(useRoute()?.slots ?? [], orchestras);
  if (machines.length === 0) return null;
  return (
    <ul className="cv-fx-machines" aria-label="Máy">
      {machines.map(({ name, on, load }) => (
        <li key={name} data-on={on}>
          <b>{name}</b> {on ? `bật, ${load}` : load}
        </li>
      ))}
    </ul>
  );
}

export function FactoryPage(props: FactoryPageProps) {
  const { orchestras, only, entries, trouble, beside, opened, onOpenPart, onSession, readOnly } =
    props;
  const now = useNow();
  const root = useRef<HTMLDivElement>(null);
  const onAnswer = entries && !readOnly ? props.onAnswer : undefined;
  const questions = useMemo(() => questionsOf(orchestras, entries), [orchestras, entries]);
  const bands = useMemo(() => bandsOf(orchestras, questions, now), [orchestras, questions, now]);
  const detail = useMemo(
    () => (opened ? detailOf(orchestras, opened, questions, now) : undefined),
    [orchestras, opened, questions, now],
  );
  const shown = bands.filter(({ id }) => only?.has(id) ?? true);
  const key = opened ? partKey(opened) : '';
  const arrived = useArrived(bands);
  useSlide(root, arrived);
  useFocusBack(root, key);
  // The part may leave the list while it is open.
  const gone = opened !== null && detail === undefined;
  useEffect(() => {
    if (gone) onOpenPart(null);
  }, [gone, onOpenPart]);
  const leave = (event: KeyboardEvent) => {
    if (event.key !== 'Escape' || !opened || event.nativeEvent.isComposing) return;
    event.stopPropagation();
    onOpenPart(null);
  };
  return (
    // Takes the focus of a press beside the cards, so that Escape still closes the part.
    <div
      className="cv-fx"
      ref={root}
      tabIndex={-1}
      style={beside === undefined ? undefined : { marginRight: beside }}
      onKeyDown={leave}
    >
      <div className="cv-fx-scroll" data-covered={detail !== undefined}>
        {trouble && (
          <p className="cv-fx-trouble" role="alert">
            {trouble}
          </p>
        )}
        <FactoryQuestions questions={questions} now={now} onAnswer={onAnswer} />
        {shown.length === 0 && (
          <p className="cv-fx-none">
            {bands.length > 0
              ? 'Dự án đang chọn chưa có việc nào.'
              : 'Chưa có việc nào. Nhắn cho một nhạc trưởng điều bạn muốn làm, việc sẽ hiện ở đây.'}
          </p>
        )}
        {shown.map((band) => (
          <FactoryBand key={band.id} {...{ band, arrived, opened: key, onOpen: onOpenPart }} />
        ))}
        <Machines orchestras={orchestras} />
      </div>
      {detail && (
        <JobDrawer
          detail={detail}
          now={now}
          readOnly={readOnly}
          onAnswer={onAnswer}
          onSession={() => onSession(detail.task, conductorFaceId(detail.ref.id))}
          onClose={() => onOpenPart(null)}
        />
      )}
    </div>
  );
}
