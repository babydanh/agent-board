import {
  type CSSProperties,
  type Dispatch,
  type FocusEvent,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';

import type { Camera, CameraAction } from './camera.js';
import { groundStep } from './camera.js';
import { Icon } from './Icon.js';
import type { Size } from './layout.js';

const ZOOM_IN = 1.25;
const ZOOM_OUT = 0.8;
const WHEEL_IN = 1.1;
const WHEEL_OUT = 0.91;
const LINE_PX = 16;
const ARROW_STEP = 80;
/** A pointer that moved less than this was a click. */
const DRAG_FROM = 5;
const EDGE = 20;
/** What the wheel scrolls itself: a command, and the terminal one works in. */
const PRESSES = ".q, .cv-tile:is(:focus-within, [data-wide='true'])";
const SCROLLS = ".cmd, .cv-tile:is(:focus-within, [data-wide='true'])";

const ARROWS: Record<string, [number, number]> = {
  ArrowLeft: [ARROW_STEP, 0],
  ArrowRight: [-ARROW_STEP, 0],
  ArrowUp: [0, ARROW_STEP],
  ArrowDown: [0, -ARROW_STEP],
};

interface Props {
  camera: Camera;
  move: Dispatch<CameraAction>;
  /** The size of what is drawn. */
  box: Size;
  /** Room at the bottom covered by the message box. */
  reserved: number;
  /** The width a panel takes on the right. */
  beside?: number;
  /** On a phone the content is a list, read from its top. */
  list: boolean;
  /** The smallest zoom that fitting may choose. */
  floor?: number;
  /** The height of all there is, when `box` is only its first part. */
  tall?: number;
  children: ReactNode;
}

/** The pannable, zoomable ground of both canvases. */
export function Surface({
  camera,
  move,
  box,
  reserved,
  beside,
  list,
  floor = 0,
  tall,
  children,
}: Props) {
  const root = useRef<HTMLDivElement>(null);
  const press = useRef<{ x: number; y: number; dragged: boolean } | null>(null);
  const [dragging, setDragging] = useState(false);
  const { size, far, round, k } = camera;

  useLayoutEffect(() => {
    const element = root.current!;
    const measure = () =>
      move({
        type: 'resize',
        size: { width: element.clientWidth, height: element.clientHeight },
      });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [move]);

  useLayoutEffect(() => {
    const sized = { width: box.width, height: box.height };
    move({ type: 'fit', box: sized, reserved, list, floor, tall, beside });
  }, [move, box.width, box.height, reserved, beside, list, floor, tall, size, far, round]);

  // React attaches wheel listeners as passive; this one has to stop the page from zooming.
  useEffect(() => {
    const element = root.current!;
    const wheel = (event: WheelEvent) => {
      if (!event.ctrlKey && (event.target as Element).closest(SCROLLS)) return;
      event.preventDefault();
      if (event.ctrlKey) {
        const rect = element.getBoundingClientRect();
        const at = { x: event.clientX - rect.left, y: event.clientY - rect.top };
        move({ type: 'zoom', factor: event.deltaY < 0 ? WHEEL_IN : WHEEL_OUT, at, ease: false });
        return;
      }
      const unit = event.deltaMode === WheelEvent.DOM_DELTA_PIXEL ? 1 : LINE_PX;
      move({ type: 'pan', dx: -event.deltaX * unit, dy: -event.deltaY * unit });
    };
    // First here: a terminal under the pointer keeps the wheel for itself, also with Ctrl.
    const how = { passive: false, capture: true };
    element.addEventListener('wheel', wheel, how);
    return () => element.removeEventListener('wheel', wheel, how);
  }, [move]);

  const down = (event: PointerEvent) => {
    press.current = null;
    if (event.button !== 0 || (event.target as Element).closest(PRESSES)) return;
    press.current = { x: event.clientX, y: event.clientY, dragged: false };
  };
  const drag = (event: PointerEvent) => {
    const from = press.current;
    if (!from || event.buttons === 0) return;
    const [dx, dy] = [event.clientX - from.x, event.clientY - from.y];
    if (!from.dragged && Math.hypot(dx, dy) < DRAG_FROM) return;
    if (!from.dragged) {
      root.current?.setPointerCapture(event.pointerId);
      setDragging(true);
    }
    press.current = { x: event.clientX, y: event.clientY, dragged: true };
    move({ type: 'pan', dx, dy });
  };

  const keys = (event: KeyboardEvent) => {
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    if ((event.target as Element).closest('input, .cmd, .cv-tile')) return;
    const arrow = ARROWS[event.key];
    if (arrow) move({ type: 'pan', dx: arrow[0], dy: arrow[1] });
    else if (event.key === '+' || event.key === '=') zoomBy(ZOOM_IN);
    else if (event.key === '-') zoomBy(ZOOM_OUT);
    else if (event.key === '0') move({ type: 'refit' });
    else return;
    event.preventDefault();
  };

  /** Tab can reach a job outside the window: bring it in. */
  const reveal = (event: FocusEvent) => {
    if (!event.target.matches(':focus-visible') || !event.target.closest('.world')) return;
    const frame = root.current!.getBoundingClientRect();
    // A terminal keeps what takes its keys far out to the left: the terminal is what is seen.
    const seen = event.target.closest('.xterm') ?? event.target;
    const rect = seen.getBoundingClientRect();
    const bottom = frame.bottom - reserved - EDGE;
    const shift = (start: number, end: number, min: number, max: number) =>
      start < min ? min - start : end > max ? max - end : 0;
    const dx = shift(rect.left, rect.right, frame.left + EDGE, frame.right - EDGE);
    const dy = shift(rect.top, rect.bottom, frame.top + EDGE, bottom);
    if (dx || dy) move({ type: 'pan', dx, dy });
  };

  const zoomBy = (factor: number) => move({ type: 'zoom', factor, ease: true });

  return (
    // The controls stand beside the clipped canvas, so a page may move them out over its own panels.
    <>
      <div
        ref={root}
        className={dragging ? 'canvas drag' : 'canvas'}
        role="group"
        aria-label="Canvas. Mũi tên để dời, cộng trừ để phóng, 0 để vừa khung"
        tabIndex={0}
        onPointerDown={down}
        onPointerMove={drag}
        onLostPointerCapture={() => setDragging(false)}
        onClickCapture={(event) => {
          if (press.current?.dragged) event.stopPropagation();
          press.current = null;
        }}
        onKeyDown={keys}
        onFocus={reveal}
        // For a ground that is drawn to move and grow with what stands on it.
        style={
          {
            '--ground-x': `${camera.x}px`,
            '--ground-y': `${camera.y}px`,
            '--ground-step': `${groundStep(k)}px`,
          } as CSSProperties
        }
      >
        <div
          className={`world${camera.ease ? ' ease' : ''}${far ? ' far' : ''}`}
          style={{ transform: `translate(${camera.x}px,${camera.y}px) scale(${k})` }}
        >
          {children}
        </div>
      </div>
      <div className="zoom" data-held={camera.held}>
        <button type="button" className="ic" aria-label="Thu nhỏ" onClick={() => zoomBy(ZOOM_OUT)}>
          <Icon name="minus" />
        </button>
        <button
          type="button"
          className="ic"
          aria-label="Vừa khung"
          onClick={() => move({ type: 'refit' })}
        >
          <Icon name="fit" />
        </button>
        <button type="button" className="ic" aria-label="Phóng to" onClick={() => zoomBy(ZOOM_IN)}>
          <Icon name="plus" />
        </button>
      </div>
    </>
  );
}
