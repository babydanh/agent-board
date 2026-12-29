import { fitZoom, NARROW_STAGE, NODE_WIDTH, type Point, type Size, ZOOM_MIN } from './layout.js';

const ZOOM_MAX = 2;
/** Below this zoom only big titles are drawn. */
const FAR_BELOW = 0.6;
const FAR_FIT_MAX = 0.9;
const LIST_TOP = 56;
const LIST_MARGIN = 24;
/** Narrower than this beside a panel, the picture stands under it instead. */
const BESIDE_LEAST = 480;

export interface Camera extends Point {
  k: number;
  size: Size;
  /** The user moved or zoomed; new jobs no longer change the picture. */
  held: boolean;
  far: boolean;
  ease: boolean;
  /** A fit has been drawn at this size, so the next one may glide. */
  settled: boolean;
  /** Counts "fit" presses, so each one is acted on. */
  round: number;
}

export type CameraAction =
  | { type: 'resize'; size: Size }
  | { type: 'refit' }
  /** `list` is the phone's single column, shown from its top at reading size. */
  /** `floor` is the smallest zoom a fit may choose: what is larger starts at its corner and is panned. */
  /** `tall` is the height of all there is, when `box` is only its first part. */
  /** `beside` is the width a panel takes on the right. */
  | {
      type: 'fit';
      box: Size;
      reserved: number;
      list: boolean;
      floor?: number;
      tall?: number;
      beside?: number;
    }
  | { type: 'pan'; dx: number; dy: number }
  /** Glides to one thing, drawn no smaller than `least` while it fits. */
  | { type: 'aim'; box: Point & Size; beside: number; reserved: number; least: number }
  | { type: 'zoom'; factor: number; at?: Point; ease: boolean };

export const START: Camera = {
  x: 0,
  y: 0,
  k: 1,
  size: { width: 0, height: 0 },
  held: false,
  far: false,
  ease: false,
  settled: false,
  round: 0,
};

function fit(state: Camera, fitted: Extract<CameraAction, { type: 'fit' }>): Camera {
  const { box, reserved, list, floor = 0, tall = box.height, beside = 0 } = fitted;
  const { size, far } = state;
  if (state.held || size.width === 0) return state;
  const shown = { ...state, ease: state.settled, settled: true };
  if (list && size.width < NARROW_STAGE) {
    const k = Math.max(0.8, Math.min(1, (size.width - LIST_MARGIN) / NODE_WIDTH));
    return { ...shown, k, x: (size.width - box.width * k) / 2, y: LIST_TOP };
  }
  const width = size.width - beside >= BESIDE_LEAST ? size.width - beside : size.width;
  // A panel with no room beside it lies over the picture: all of it is shown, from the top, as
  // the mock-up does, and the panel is what gets read.
  const covered = beside > 0 && width === size.width;
  const least = covered ? ZOOM_MIN : floor;
  // A floor the caller chose stands in for the usual one, also when it is lower.
  const zoom = fitZoom(box, { width, height: size.height }, reserved, least || undefined);
  // Big titles change the heights, so the caller lays out and fits again. Auto-fit never
  // switches back by itself: the two layouts could take turns for ever.
  if (!far && least === 0 && zoom < FAR_BELOW) return { ...state, far: true };
  const k = far ? Math.min(FAR_FIT_MAX, zoom) : zoom;
  const middle = (width - box.width * k) / 2;
  const x = least > 0 ? Math.max(LIST_MARGIN, middle) : middle;
  const room = size.height - reserved;
  const around = (height: number) => Math.max(LIST_MARGIN, (height - box.height * k) / 2);
  // With more below, the picture starts at its top rather than around its first part. A phone
  // shows little else, so there the first part takes the middle all the same.
  const middled = !covered && (size.width < NARROW_STAGE || tall * k <= room);
  const y = middled ? around(room) : LIST_MARGIN;
  return { ...shown, k, x, y };
}

/** Kept around what the picture was aimed at. */
const AIM_MARGIN = 24;

function aim(state: Camera, aimed: Extract<CameraAction, { type: 'aim' }>): Camera {
  const { box, beside, reserved, least } = aimed;
  const { size } = state;
  if (size.width === 0) return state;
  const width = size.width - beside >= BESIDE_LEAST ? size.width - beside : size.width;
  const height = size.height - reserved;
  const fits = Math.min(
    (width - 2 * AIM_MARGIN) / box.width,
    (height - 2 * AIM_MARGIN) / box.height,
  );
  const k = Math.max(ZOOM_MIN, Math.min(fits, Math.max(state.k, least)));
  return {
    ...state,
    k,
    x: width / 2 - (box.x + box.width / 2) * k,
    y: height / 2 - (box.y + box.height / 2) * k,
    held: true,
    far: k < FAR_BELOW,
    ease: true,
  };
}

const GROUND_STEP = 26;
/** Closer than this the dots of the ground would run into a grey. */
const GROUND_LEAST = 16;

/** How far apart the dots of the ground stand at a zoom. */
export function groundStep(k: number): number {
  let step = GROUND_STEP * k;
  while (step > 0 && step < GROUND_LEAST) step *= 2;
  return step;
}

export function camera(state: Camera, action: CameraAction): Camera {
  switch (action.type) {
    case 'resize': {
      const { size, held, far } = state;
      if (size.width === action.size.width && size.height === action.size.height) return state;
      return { ...state, size: action.size, settled: false, ease: false, far: held && far };
    }
    case 'refit':
      return { ...state, held: false, far: false, round: state.round + 1 };
    case 'fit':
      return fit(state, action);
    case 'aim':
      return aim(state, action);
    case 'pan':
      return {
        ...state,
        x: state.x + action.dx,
        y: state.y + action.dy,
        held: true,
        ease: false,
      };
    case 'zoom': {
      const at = action.at ?? { x: state.size.width / 2, y: state.size.height / 2 };
      // A fit may stand under the usual least; shrinking from there must not grow it.
      const least = Math.min(ZOOM_MIN, state.k);
      const k = Math.max(least, Math.min(ZOOM_MAX, state.k * action.factor));
      return {
        ...state,
        k,
        x: at.x - ((at.x - state.x) * k) / state.k,
        y: at.y - ((at.y - state.y) * k) / state.k,
        held: true,
        far: k < FAR_BELOW,
        ease: action.ease,
      };
    }
  }
}
