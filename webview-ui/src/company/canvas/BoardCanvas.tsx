/**
 * BoardCanvas: the Board's agents and work on one pannable, zoomable ground (canvasModel says what
 * is on it, canvasLayout where). It knows no protocol: a press and a right click go to the shell.
 */

import {
  type CSSProperties,
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
  useSyncExternalStore,
} from 'react';
import { createPortal } from 'react-dom';

import type { ProjectTreeNode } from '../../../../core/src/messages.js';
import type { Orchestra, OrchestraJob } from '../../../../core/src/orchestra.js';
import { type Camera, camera as moveCamera, START } from '../../orchestra/camera.js';
import { draftKey } from '../../orchestra/client.js';
import { Surface } from '../../orchestra/Surface.js';
import type { AgentMenuRequest, AgentMenuSubject } from '../agentMenu.js';
import type { CompanyViewState } from '../companyState.js';
import { Icon } from '../components/Icon.js';
import { projectMenuContext } from '../projects/projectNodeTargets.js';
import { SessionFace } from '../projects/SessionFace.js';
import { useAgentMenuGestures } from '../useAgentMenuGestures.js';
import { useNow } from '../useNow.js';
import { useAdded } from './added.js';
import { BandHead } from './BandHead.js';
import {
  type Drawn,
  gateKey,
  inOrder,
  layoutItems,
  type RestedRow,
  sizeOf,
  wireHues,
} from './canvasItems.js';
import {
  type Box,
  type CanvasEdge,
  isDrawn,
  layoutCanvas,
  PHONE_ZOOM,
  projectKey,
} from './canvasLayout.js';
import {
  type CanvasFace,
  type CanvasGroup,
  type CanvasItem,
  type CanvasWork,
  conductorFaceId,
  faceLook,
  facesIn,
  LIGHT_ABOVE,
  menuSubjectOf,
} from './canvasModel.js';
import type { CanvasPrefs } from './canvasPrefs.js';
import { gateLabel, wireInto } from './canvasWires.js';
import { type ChildAction, ChildCard } from './ChildCard.js';
import { useEffectsOf } from './effects.js';
import { FaceCard, RestingFace, WorkCard } from './FaceCard.js';
import { LeadCard } from './LeadCard.js';
import { useLit } from './lit.js';
import { HOME_NAME } from './machines.js';
import { useMotion } from './motion.js';
import { RestRow } from './RestRow.js';
import { atRest } from './roles.js';
import { givenTo, markOf, progressWords, tally, type Task, taskGroups, timingOf } from './tasks.js';
import { type Grab, Tile } from './Tile.js';
import {
  dropped,
  frameKey,
  layoutTiles,
  type MovedTiles,
  moveTiles,
  type Shift,
  STILL,
  stretch,
  stretched,
  type TileLayout,
  UNTOUCHED,
  wideBox,
} from './tileLayout.js';
import { followedKeys, wallCards } from './wallCards.js';
import { type DrawnWire, Wires } from './Wires.js';

/** Room the message box covers at the foot of the canvas. */
const DOCK_SPACE = 116;
/** What the tool bar takes there, below a tile that fills the window. */
const TOOLS_SPACE = 68;
/** A fit shows the whole project down to this; a larger one is panned. */
const READING_ZOOM = 0.45;
/** Below this width of the window the tree stands in one column: beside the panel, three do not fit. */
export const NARROW_WINDOW = 900;
/** Terminals are large: their first fit may go lower, and below `TINY` only names are drawn. */
const TILES_ZOOM = 0.24;
/** The tile of who asks is brought near enough to be read. */
const ANSWER_ZOOM = 0.8;
const TINY = 0.4;
/** A pointer that moved less than this (px) only pressed. */
const DRAG_FROM = 4;
/** Kept between an opened face and the edge of the window. */
const REVEAL_MARGIN = 48;
const REST_STEP = 30;
const STRIP_SIDE = 28;
const MORE_WORK = 80;

export interface Asked {
  id: string;
  keys: readonly string[];
}

/** Work that was pressed: the tile of who has it, else `under`, of who gave it, at `since`. */
export interface Finding {
  key: string;
  under: string;
  since?: number;
  round: number;
}

export interface BoardCanvasProps {
  groups: readonly CanvasGroup[];
  state: CompanyViewState;
  nodes: readonly ProjectTreeNode[];
  /** Cloud machines are there, so the menus offer cloud sessions. */
  cloud: boolean;
  /** The folder new work goes to; its project is marked while no agent is chosen. */
  targetPath: string | null;
  /** The card of the conductor the line below writes to; its project is framed. */
  addressed?: string;
  camera: CanvasPrefs['camera'];
  /** The width the open plan takes on the right. */
  beside?: number;
  /** Who waits for an answer: an item of the desk and the cards it may stand on, nearest first. */
  asked?: readonly Asked[];
  /** The item that is open at the desk; another `round` goes to its tile again. */
  answering?: { id: string; round: number };
  /** The tile the user looks for from the list of work; another `round` goes there again. */
  finding?: Finding;
  /** The press that was answered last, kept while the canvas is away. */
  found: RefObject<string | undefined>;
  /** A piece of work was pressed in the tile of who gave it. */
  onFind?: (task: Task, under: string) => void;
  /** Opens an item at the desk. */
  onAnswer?: (id: string) => void;
  onCamera: (camera: CanvasPrefs['camera']) => void;
  onFace: (face: CanvasFace) => void;
  onWork: (work: CanvasWork) => void;
  onGroup: (group: CanvasGroup) => void;
  onFold: (groupId: string) => void;
  /** Asks for the view that lists every piece of work. */
  onAllWork: () => void;
  unfolded: ReadonlySet<string>;
  /** The only project shown, or null for all. */
  project: string | null;
  onMenu: (request: AgentMenuRequest) => void;
  /** Does something to a conductor's child; resolves with why it did not go. */
  onChild: (id: string, job: OrchestraJob, action: ChildAction) => Promise<string>;
  /** Stops a conductor's whole orchestra. */
  onHalt: (id: string) => void;
  readOnly: boolean;
  /** The sizes and the order the user gave the terminals. */
  moved: MovedTiles;
  onMoved: (moved: MovedTiles) => void;
  /** The place in the bar above for how large the picture is. */
  zoomSlot?: HTMLElement | null;
  /** For the load of each machine. */
  orchestras: readonly Orchestra[];
}

/** Every item, a parent before its children. */
const flat = (items: readonly CanvasItem[], depth = 0): Drawn[] =>
  items.flatMap((item) => [{ item, depth }, ...flat(item.children, depth + 1)]);

/** How long a tile the keyboard left still stays: it does not fold under the press that left it. */
const LINGER_MS = 400;

/** The tiles in use, of those that could fold: the one with the keyboard and the one it was in a
 * moment ago, and those `held` for another reason. */
function useKept(
  foldable: ReadonlySet<string>,
  focused: string | null,
  held: readonly (string | null | undefined)[],
): ReadonlySet<string> {
  const [left, setLeft] = useState<string | null>(null);
  useEffect(() => {
    const timer = window.setTimeout(() => setLeft(focused), LINGER_MS);
    return () => window.clearTimeout(timer);
  }, [focused]);
  const kept = [...foldable].filter((key) => key === focused || key === left || held.includes(key));
  // The same tiles are the same set, or the whole layout would be made again.
  const names = JSON.stringify(kept);
  return useMemo(() => new Set(JSON.parse(names) as string[]), [names]);
}

function workMenu({ subject, id }: CanvasWork): AgentMenuSubject {
  switch (subject.kind) {
    case 'workItem':
    case 'squad':
      return subject;
    case 'task':
      return { kind: 'task', taskId: subject.taskId, sessionId: null, drawer: null };
    case 'plan':
      return {
        kind: 'planning',
        promptId: id.slice('plan:'.length),
        sessionId: subject.sessionId,
      };
  }
}

function startCamera(saved: CanvasPrefs['camera']): Camera {
  if (saved === null || saved.narrow !== window.innerWidth < NARROW_WINDOW) return START;
  const { x, y, k } = saved;
  return { ...START, x, y, k, held: true, far: k < 0.6 };
}

function watchWindow(changed: () => void): () => void {
  window.addEventListener('resize', changed);
  return () => window.removeEventListener('resize', changed);
}

function GroupHead({
  group,
  unfolded,
  chosen,
  nodes,
  cloud,
  onGroup,
  onFold,
  onMenu,
}: {
  group: CanvasGroup;
  unfolded: boolean;
  chosen: boolean;
} & Pick<BoardCanvasProps, 'nodes' | 'cloud' | 'onGroup' | 'onFold' | 'onMenu'>) {
  const { node } = group;
  const subject: AgentMenuSubject =
    node === null
      ? { kind: 'sleeping', paneId: '', drawer: null }
      : { kind: 'projectNode', node, menu: projectMenuContext(nodes, node, cloud) };
  const gestures = useAgentMenuGestures<HTMLButtonElement>(subject, onMenu);
  return (
    <header className="cv-head">
      <Icon name="folder" />
      <button
        type="button"
        className="cv-title"
        title={group.folderPath ?? undefined}
        aria-pressed={chosen}
        aria-label={`Dự án ${group.name}, ${group.total} phiên, ${group.working} đang chạy, ${group.waiting} chờ bạn`}
        onClick={() => onGroup(group)}
        {...(node === null ? {} : gestures)}
      >
        {group.name}
      </button>
      {group.waiting > 0 && (
        <span className="cv-waiting" title={`${group.waiting} chờ bạn`}>
          {group.waiting}
        </span>
      )}
      <span className="cv-head-tools">
        {(group.resting.length > 0 || unfolded) && (
          <button
            type="button"
            className="cv-tool cv-others"
            aria-expanded={unfolded}
            title={unfolded ? 'Gập phiên khác' : 'Hiện phiên khác'}
            onClick={() => onFold(group.id)}
          >
            <Icon name={unfolded ? 'chevron-up' : 'chevron-down'} />
            {unfolded ? 'Gập phiên khác' : `Phiên khác ${group.resting.length}`}
          </button>
        )}
        {node !== null && (
          <button
            type="button"
            className="cv-tool"
            aria-label={`Thao tác với ${group.name}`}
            title="Phiên mới, thư mục, cài đặt"
            onClick={(event) => {
              // A key press has no pointer position: the menu opens at the button.
              const box = event.currentTarget.getBoundingClientRect();
              onMenu({
                subject,
                anchor:
                  event.detail === 0
                    ? { x: box.left, y: box.bottom }
                    : { x: event.clientX, y: event.clientY },
                returnFocus: event.currentTarget,
              });
            }}
          >
            <Icon name="plus" />
          </button>
        )}
      </span>
    </header>
  );
}

function RestingStrip({
  group,
  width,
  menus,
  props,
}: {
  group: CanvasGroup;
  width: number;
  menus: Menus;
  props: BoardCanvasProps;
}) {
  const forWork = group.moreWork > 0 ? MORE_WORK : 0;
  const room = Math.floor((width - 2 * STRIP_SIDE - forWork) / REST_STEP);
  const shown =
    group.resting.length > room ? group.resting.slice(0, Math.max(1, room - 1)) : group.resting;
  const more = group.resting.length - shown.length;
  return (
    <div className="cv-strip">
      {shown.map((face) => (
        <RestingFace
          key={face.id}
          face={face}
          menu={menus.get(face) ?? null}
          onOpen={props.onFace}
          onMenu={props.onMenu}
        />
      ))}
      {more > 0 && (
        <button
          type="button"
          className="cv-more"
          aria-label={`Hiện thêm ${more} phiên khác`}
          onClick={() => props.onFold(group.id)}
        >
          +{more}
        </button>
      )}
      {group.moreWork > 0 && (
        <button type="button" className="cv-more cv-more--work" onClick={props.onAllWork}>
          +{group.moreWork} việc
        </button>
      )}
    </div>
  );
}

type Menus = ReadonlyMap<CanvasFace | CanvasWork, AgentMenuSubject | null>;

function faceMenu(
  face: CanvasFace,
  { state, nodes, cloud }: Pick<BoardCanvasProps, 'state' | 'nodes' | 'cloud'>,
) {
  const { subject } = face;
  if (subject.kind === 'conductor' || subject.kind === 'job') return null;
  return menuSubjectOf(subject, state, nodes, cloud);
}

const progressOf = (tasks: readonly Task[] | undefined) => tasks && progressWords(tally(tasks));

export function BoardCanvas(props: BoardCanvasProps) {
  const { groups, unfolded, targetPath, onCamera } = props;
  const [camera, move] = useReducer(moveCamera, props.camera, startCamera);
  const width0 = useSyncExternalStore(watchWindow, () => window.innerWidth);
  const narrow = width0 < NARROW_WINDOW;
  const { moved } = props;
  const items = useMemo(() => groups.flatMap((group) => flat(group.items)), [groups]);
  const chosen = items.find(({ item }) => item.kind === 'face' && item.face.selected)?.item.key;
  const [focused, setFocused] = useState<string | null>(null);
  const [live, setLive] = useState<string | null>(null);
  /** The tile that fills the window. */
  const [wide, setWide] = useState<string | null>(null);
  const resting = useMemo(
    () => new Set(props.orchestras.filter(atRest).map((one) => one.id)),
    [props.orchestras],
  );
  const foldable = useMemo(() => new Set([...resting].map((id) => conductorFaceId(id))), [resting]);
  const { asked, answering, finding } = props;
  const kept = useKept(foldable, focused, [
    chosen,
    wide,
    finding?.key,
    finding?.under,
    ...(asked ?? []).flatMap((one) => one.keys),
  ]);
  // On a wide window terminals; on a phone the small cards, one under another.
  const base = useMemo<TileLayout>(() => {
    const drawn = groups.map((group) => ({
      id: group.id,
      // Beside terminals a row of small faces says nothing: they wait behind the button above.
      strip: (narrow ? group.resting.length : 0) + group.moreWork > 0,
      items: layoutItems(group.items, { resting, unfolded, kept }),
    }));
    return narrow
      ? {
          ...layoutCanvas(drawn, true),
          frames: [],
          links: [],
          kinds: new Map(),
          origins: new Map(),
          corner: { x: 0, y: 0 },
        }
      : layoutTiles(drawn, moved);
  }, [groups, narrow, moved, resting, unfolded, kept]);
  /** What the pointer holds and how far it took it. */
  const [dragged, setDragged] = useState<{ key: string; shift: Shift } | null>(null);
  const layout = useMemo(
    () => (dragged === null ? base : moveTiles(base, { [dragged.key]: dragged.shift })),
    [base, dragged],
  );
  const world = useRef<HTMLDivElement>(null);
  // A card moves out of the one a wire brings it from.
  const parents = useMemo(
    () => new Map(layout.edges.map((edge) => [edge.to, edge.from])),
    [layout],
  );
  // A frame right before what is in it: when not all may glide, those that do go together.
  const standing = useMemo(() => {
    const framed = layout.frames
      .filter((one) => one.keys.length > 1)
      .flatMap((one) => [
        [frameKey(one.lead), one.box] as const,
        ...one.keys.map((key) => [key, layout.items.get(key)!] as const),
      ]);
    return new Map([...framed, ...layout.items]);
  }, [layout]);
  // A dragged terminal is under the pointer already; let go, it glides to its place.
  useMotion(world, standing, parents, dragged !== null);
  useEffectsOf(world, layout.items, props.orchestras);
  const faces = useMemo(
    () =>
      new Map(
        items.flatMap(({ item }) => (item.kind === 'face' ? [[item.key, item.face] as const] : [])),
      ),
    [items],
  );
  // Every wire of a family has the colour of the card the family starts at.
  const hues = useMemo(
    () =>
      new Map(
        groups.flatMap((group) =>
          group.items.flatMap((root) => {
            const hue = root.kind === 'face' ? root.face.hue : 0;
            const keys = [...flat([root]).map(({ item }) => item.key), gateKey(root.key)];
            return keys.map((key) => [key, hue] as const);
          }),
        ),
      ),
    [groups],
  );

  const wireHue = useMemo(
    () =>
      wireHues(
        groups.flatMap((group) => group.items),
        narrow,
      ),
    [groups, narrow],
  );

  // Kept while the picture moves, or every card would be drawn again at each step.
  const { state, nodes, cloud } = props;
  const menus = useMemo<Menus>(() => {
    const faces = groups.flatMap((group) => [...group.resting, ...facesIn(group.items)]);
    return new Map<CanvasFace | CanvasWork, AgentMenuSubject | null>([
      ...faces.map((face) => [face, faceMenu(face, { state, nodes, cloud })] as const),
      ...items.flatMap(({ item }) =>
        item.kind === 'work' ? [[item.work, workMenu(item.work)] as const] : [],
      ),
    ]);
  }, [groups, items, state, nodes, cloud]);

  // From here on the picture is the user's: the panel this opens must not shrink it.
  const { onFace, onWork } = props;
  const openFace = useCallback(
    (face: CanvasFace) => {
      move({ type: 'pan', dx: 0, dy: 0 });
      onFace(face);
    },
    [onFace],
  );
  const openWork = useCallback(
    (work: CanvasWork) => {
      move({ type: 'pan', dx: 0, dy: 0 });
      onWork(work);
    },
    [onWork],
  );

  const { x, y, k, held } = camera;
  const zoom = useRef(k);
  useEffect(() => {
    zoom.current = k;
  }, [k]);
  const { onMoved } = props;
  // Something put left of all or above it moves the corner of the ground: what is seen stays.
  const corner = useRef({ x: 0, y: 0 });
  useLayoutEffect(() => {
    const was = corner.current;
    corner.current = base.corner;
    const [dx, dy] = [was.x - base.corner.x, was.y - base.corner.y];
    if (held && (dx !== 0 || dy !== 0)) move({ type: 'pan', dx: dx * k, dy: dy * k });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only a moved corner asks for it
  }, [base.corner.x, base.corner.y]);
  // A tile is not drawn again for the moves of others, so what it was given knows only older ones.
  const places = useRef({ moved, base });
  useEffect(() => {
    places.current = { moved, base };
  }, [moved, base]);
  const grab: Grab = (event, key, how, onPress) => {
    if (event.button !== 0 || (event.target as Element).closest('button')) return;
    // Else the ground would be dragged along.
    event.stopPropagation();
    const from = { x: event.clientX, y: event.clientY };
    const over = new AbortController();
    let next: Shift | null = null;
    let frame = 0;
    const follow = (at: PointerEvent) => {
      const [across, down] = [at.clientX - from.x, at.clientY - from.y];
      if (next === null && Math.hypot(across, down) < DRAG_FROM) return;
      const [dx, dy] = [across / zoom.current, down / zoom.current];
      const size = places.current.base.items.get(key);
      next =
        how === 'move' || size === undefined
          ? { ...STILL, dx, dy }
          : stretch(STILL, how, dx, dy, size);
      // One picture a frame, however often the mouse reports.
      frame ||= requestAnimationFrame(() => {
        frame = 0;
        if (next) setDragged({ key, shift: next });
      });
    };
    const drop = () => {
      over.abort();
      cancelAnimationFrame(frame);
      const now = places.current;
      if (next) {
        // From here on the picture is the user's: a new fit would take the tile elsewhere.
        move({ type: 'pan', dx: 0, dy: 0 });
        onMoved((how === 'move' ? dropped : stretched)(now.base, now.moved, key, next));
      } else onPress?.();
      setDragged(null);
    };
    window.addEventListener('pointermove', follow, { signal: over.signal });
    window.addEventListener('pointerup', drop, { signal: over.signal });
    window.addEventListener('pointercancel', drop, { signal: over.signal });
  };
  const followed = useMemo(
    // Also those that are over: what they said is read after they end.
    () => followedKeys(wallCards(props.orchestras, null, false)),
    [props.orchestras],
  );
  const conductors = useMemo(
    () => new Map(props.orchestras.map((one) => [one.id, one])),
    [props.orchestras],
  );
  const now = useNow();
  const added = useAdded(props.orchestras, now);
  const tasks = useMemo(
    () =>
      new Map(taskGroups(props.orchestras, { now, added }).map((group) => [group.id, group.tasks])),
    [props.orchestras, now, added],
  );
  // Told from the corner, which is not known yet when the page opens again.
  const [left, top] = [x + base.corner.x * k, y + base.corner.y * k];
  useEffect(() => {
    const kept = held ? { x: left, y: top, k, narrow } : null;
    const timer = window.setTimeout(() => onCamera(kept), 300);
    return () => window.clearTimeout(timer);
  }, [left, top, k, held, narrow, onCamera]);
  // One column and many share no places, nor do one project and all: the picture starts again.
  const place = `${narrow}:${props.project ?? ''}`;
  const shownPlace = useRef(place);
  useEffect(() => {
    if (shownPlace.current === place) return;
    shownPlace.current = place;
    move({ type: 'refit' });
  }, [place]);

  // An agent chosen here or anywhere else is brought into sight, once per choice, without a jump
  // when it already is.
  const chosenBox = chosen === undefined ? undefined : layout.items.get(chosen);
  const { width, height } = camera.size;
  // Before the first fit the camera is nowhere yet.
  const placed = camera.settled || held;
  useEffect(() => {
    if (chosenBox === undefined || width === 0 || !placed) return;
    // A fitted picture has the head in it, whose panel is open from the start.
    if (!held && faces.get(chosen!)?.head) return;
    const shift = (start: number, length: number, room: number) => {
      if (start < REVEAL_MARGIN) return REVEAL_MARGIN - start;
      return Math.min(0, Math.max(REVEAL_MARGIN - start, room - REVEAL_MARGIN - start - length));
    };
    const dx = shift(x + chosenBox.x * k, chosenBox.width * k, width);
    const dy = shift(y + chosenBox.y * k, chosenBox.height * k, height - DOCK_SPACE);
    if (dx !== 0 || dy !== 0) move({ type: 'pan', dx, dy });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only a new choice or a new window size moves the picture
  }, [chosen, width, height, placed]);

  // The item of the desk that stands on each card; a card with several opens the first.
  const askedOn = useMemo(() => {
    const on = new Map<string, string>();
    const at = new Map<string, string>();
    for (const { id, keys } of asked ?? []) {
      const key = keys.find((one) => layout.items.has(one));
      if (key === undefined) continue;
      at.set(id, key);
      if (!on.has(key)) on.set(key, id);
    }
    return { on, at };
  }, [asked, layout]);
  const asker = answering && askedOn.at.get(answering.id);
  const askerBox = asker === undefined ? undefined : layout.items.get(asker);
  useEffect(() => {
    if (askerBox === undefined || width === 0 || !placed) return;
    // Someone types in another tile: it does not go from under the hands.
    if (document.activeElement?.matches('.cv-tile :is(input, textarea)')) return;
    move({
      type: 'aim',
      box: askerBox,
      beside: props.beside ?? 0,
      reserved: DOCK_SPACE,
      least: ANSWER_ZOOM,
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once for each item that is opened
  }, [asker, answering?.id, answering?.round, width === 0, placed]);

  // Pressed in the list: its tile comes into sight as soon as it is drawn.
  const foundKey = finding && (layout.items.has(finding.key) ? finding.key : finding.under);
  const foundBox = foundKey === undefined ? undefined : layout.items.get(foundKey);
  const isThere = foundBox !== undefined;
  useEffect(() => {
    if (finding === undefined || foundBox === undefined || width === 0 || !placed) return;
    // The canvas may have been away since: what was brought into sight is not sought again.
    const press = `${finding.round}:${foundKey}`;
    if (props.found.current === press) return;
    props.found.current = press;
    const was = places.current.moved[foundKey!];
    if (was?.folded) onMoved({ ...places.current.moved, [foundKey!]: { ...was, folded: false } });
    move({
      type: 'aim',
      box: foundBox,
      beside: props.beside ?? 0,
      reserved: DOCK_SPACE,
      least: ANSWER_ZOOM,
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once for each press
  }, [foundKey, finding?.round, isThere, width === 0, placed]);

  // The head is chosen from the start: that lifts nothing until it is meant.
  const { lit, ...lifting } = useLit(faces.get(chosen ?? '')?.head ? undefined : chosen);
  const groupAt = (box: Box): CSSProperties => ({
    left: box.x,
    top: box.y,
    width: box.width,
    height: box.height,
  });
  // A big canvas draws only the cards near the window; the wires stay.
  const light = items.length > LIGHT_ABOVE && placed;
  const drawn = ({ item }: Drawn) =>
    layout.items.has(item.key) &&
    isDrawn(
      light,
      layout.items.get(item.key),
      item.key,
      [chosen, focused, wide, asker, foundKey],
      camera,
    );
  // The slot is what moves: a card keeps its own place inside it.
  const drawSlot = (entry: Drawn) => (
    <div
      key={entry.item.key}
      className="cv-slot"
      data-key={entry.item.key}
      style={{ '--face-hue': hues.get(entry.item.key) } as CSSProperties}
    >
      {drawItem(entry)}
    </div>
  );
  const drawItem = ({ item, depth }: Drawn) => {
    const box = layout.items.get(item.key);
    if (box === undefined) return null;
    if (item.kind === 'work')
      return (
        <WorkCard
          key={item.key}
          work={item.work}
          menu={menus.get(item.work) ?? workMenu(item.work)}
          box={box}
          onOpen={openWork}
          onMenu={props.onMenu}
        />
      );
    const { job, subject, hue, selected, waits, runsOn, model: mail } = item.face;
    const conductor =
      subject.kind === 'conductor' || subject.kind === 'job'
        ? conductors.get(subject.id)
        : undefined;
    if (!narrow && conductor !== undefined) {
      const frame = layout.frames.find((one) => one.lead === item.key);
      const alone = frame?.keys.length === 1;
      const full = wide === item.key ? wideBox(camera, TOOLS_SPACE) : undefined;
      return (
        <Tile
          key={item.key}
          face={item.face}
          orchestra={conductor}
          box={full ?? box}
          scale={full?.scale}
          onWide={() => setWide((now) => (now === item.key ? null : item.key))}
          readOnly={props.readOnly}
          follow={job !== undefined && followed.has(draftKey(conductor.id, job.id))}
          folded={!full && moved[item.key]?.folded === true}
          asked={askedOn.on.get(item.key)}
          answered={asker === item.key}
          given={job ? undefined : givenTo(props.orchestras, conductor.id)}
          timing={
            job ? undefined : timingOf(givenTo(props.orchestras, conductor.id)?.now, conductor, now)
          }
          found={foundKey === item.key ? finding : undefined}
          tasks={job ? undefined : tasks.get(conductor.id)}
          onFind={(task) => props.onFind?.(task, item.key)}
          onAnswer={props.onAnswer}
          live={live === item.key}
          onLive={() => setLive(item.key)}
          framed={frame !== undefined && !alone}
          onFold={() => {
            const all = places.current.moved;
            const was = all[item.key];
            onMoved({ ...all, [item.key]: { ...(was ?? UNTOUCHED), folded: !was?.folded } });
          }}
          onOpen={openFace}
          onHalt={() => props.onHalt(conductor.id)}
          onToggle={() => props.onFold(item.face.id)}
          onAct={(action) => (job ? props.onChild(conductor.id, job, action) : Promise.resolve(''))}
          // The one that directs a project takes all of it along.
          onGrab={(event, key, how, onPress) =>
            grab(event, frame && how === 'move' ? frameKey(key) : key, how, onPress)
          }
        />
      );
    }
    if (job !== undefined && subject.kind === 'job')
      return (
        <ChildCard
          key={item.key}
          job={job}
          name={item.face.name}
          hue={hue}
          selected={selected}
          readOnly={props.readOnly}
          {...(waits === undefined ? {} : { waits })}
          {...(item.face.changes === undefined ? {} : { changes: item.face.changes })}
          model={runsOn ?? null}
          note={mail}
          box={box}
          onOpen={() => openFace(item.face)}
          onAct={(action) => props.onChild(subject.id, job, action)}
        />
      );
    if (subject.kind === 'conductor')
      return (
        <LeadCard
          key={item.key}
          face={item.face}
          progress={progressOf(tasks.get(subject.id))}
          stands={
            conductor?.role === 'worker'
              ? markOf(conductor, givenTo(props.orchestras, conductor.id)).words
              : undefined
          }
          box={box}
          readOnly={props.readOnly}
          onOpen={openFace}
          onHalt={() => props.onHalt(subject.id)}
          onToggle={() => props.onFold(item.face.id)}
        />
      );
    const size = sizeOf(item, depth);
    return (
      <FaceCard
        key={item.key}
        face={item.face}
        menu={menus.get(item.face) ?? null}
        size={size === 'lead' || size === 'face' ? size : 'sub'}
        box={box}
        onOpen={openFace}
        onMenu={props.onMenu}
      />
    );
  };
  const drawGate = (item: CanvasItem) => {
    const box = layout.items.get(gateKey(item.key));
    if (box === undefined || item.kind !== 'face') return null;
    const children = item.children.flatMap((one) => (one.kind === 'face' ? [one.face] : []));
    const said = gateLabel(item.face, children);
    return (
      <div
        key={gateKey(item.key)}
        className="cv-slot"
        data-key={gateKey(item.key)}
        style={{ '--face-hue': item.face.hue } as CSSProperties}
      >
        <button
          type="button"
          className="cv-gate"
          data-waiting={children.some((face) => (face.job?.state ?? 'done') !== 'done')}
          style={groupAt(box)}
          aria-label={`${item.face.name}, kiểm rồi gộp, ${said}`}
          onClick={() => openFace(item.face)}
        >
          <SessionFace mood={item.face.mood} hue={item.face.hue} />
          <b>{item.face.name}</b>
          <span>Kiểm rồi gộp</span>
          <em>{said}</em>
          {item.face.model !== null && <small>{item.face.model}</small>}
        </button>
      </div>
    );
  };
  const stateOf = (group: CanvasGroup, edge: CanvasEdge) => {
    const gated = group.items.find((item) => gateKey(item.key) === edge.to);
    if (gated === undefined) {
      const face = faces.get(edge.to);
      const conductor =
        face?.subject.kind === 'conductor' ? conductors.get(face.subject.id) : undefined;
      return conductor && atRest(conductor) ? 'off' : wireInto(face);
    }
    const checking = gated.kind === 'face' && gated.face.mood === 'work';
    return checking && gated.children.every((one) => faces.get(one.key)?.job?.state !== 'run')
      ? 'run'
      : 'wait';
  };
  const edgesOf = (group: CanvasGroup) =>
    layout.edges.filter(
      (edge) => edge.to === projectKey(group.id) || layout.groupOf.get(edge.to) === group.id,
    );
  const wiresIn = (group: CanvasGroup): DrawnWire[] =>
    edgesOf(group).map((edge) => ({
      from: edge.from,
      to: edge.to,
      path: edge.path,
      state: stateOf(group, edge),
      hue: wireHue.get(edge.to) ?? 0,
      project: edge.from === projectKey(group.id),
    }));
  const drawRow = ({ key, lead, crew }: RestedRow) => {
    const box = layout.items.get(key);
    if (box === undefined) return null;
    return (
      <div
        key={key}
        className="cv-slot"
        data-key={key}
        style={{ '--face-hue': hues.get(lead) } as CSSProperties}
      >
        <RestRow
          crew={crew}
          open={unfolded.has(key)}
          lead={faces.get(lead)?.name ?? ''}
          box={box}
          onPress={() => props.onFold(key)}
        />
      </div>
    );
  };
  const drawGroup = (group: CanvasGroup) => {
    const box = layout.groups.get(group.id);
    const project = layout.projects.get(group.id);
    if (box === undefined || project === undefined) return null;
    const target = targetPath !== null && group.folderPath === targetPath;
    return (
      <section
        key={group.id}
        className="cv-group"
        style={groupAt(box)}
        aria-label={group.name}
        data-target={target && chosen === undefined}
        data-addressed={group.items.some((item) => item.key === props.addressed)}
        data-stacked={narrow}
        data-tiles={!narrow}
      >
        {/* The world's own places, seen from this corner of it: a project's agents are read, and
            reached with Tab, inside their project. */}
        <div className="cv-family" style={{ left: -box.x, top: -box.y }}>
          <div className="cv-node" style={groupAt(project)}>
            <GroupHead
              group={group}
              unfolded={unfolded.has(group.id)}
              chosen={target}
              nodes={props.nodes}
              cloud={props.cloud}
              onGroup={props.onGroup}
              onFold={props.onFold}
              onMenu={props.onMenu}
            />
          </div>
          {layout.bands
            .filter((band) => band.group === group.id)
            .map((band) => (
              <div
                key={band.key}
                className="cv-band"
                style={groupAt(band.box)}
                data-cloud={band.name !== HOME_NAME}
              >
                <BandHead name={band.name} orchestras={props.orchestras} />
              </div>
            ))}
          {layout.frames
            .filter((one) => layout.groupOf.get(one.lead) === group.id && one.keys.length > 1)
            .map((one) => {
              const face = faces.get(one.lead);
              if (face === undefined) return null;
              return (
                <div
                  key={one.lead}
                  className="cv-frame"
                  data-key={frameKey(one.lead)}
                  style={{ ...groupAt(one.box), '--face-hue': face.hue } as CSSProperties}
                  onPointerDown={(event) => grab(event, frameKey(one.lead), 'move')}
                >
                  <header>
                    <SessionFace mood={face.mood} hue={face.hue} {...faceLook(face)} />
                    <b>{face.name}</b>
                  </header>
                </div>
              );
            })}
          <Wires wires={wiresIn(group)} lit={lit} still={dragged !== null} />
          {inOrder(group.items, resting).map((one) =>
            'row' in one ? drawRow(one.row) : drawn(one) && drawSlot(one),
          )}
          {group.items.map(drawGate)}
        </div>
        {(narrow ? group.resting.length : 0) + group.moreWork > 0 && (
          <RestingStrip
            group={narrow ? group : { ...group, resting: [] }}
            width={box.width}
            menus={menus}
            props={{ ...props, onFace: openFace }}
          />
        )}
      </section>
    );
  };
  // The fit is for the first project: the others stand under it and are panned to.
  const first = layout.groups.values().next().value;
  return (
    <div
      ref={world}
      className="board-canvas"
      data-testid="board-canvas"
      data-tiny={!narrow && !wide && k < TINY}
      data-tiles={!narrow}
      // What one takes hold of stays as wide as the pointer needs, however far away.
      style={{ '--hold': `${8 / k}px` } as CSSProperties}
      {...lifting}
      onFocus={(event) => {
        lifting.onFocus(event);
        setFocused(event.target.closest<HTMLElement>('[data-key]')?.dataset.key ?? null);
      }}
    >
      <Surface
        camera={camera}
        move={move}
        box={{ width: layout.width, height: first?.height ?? layout.height }}
        reserved={DOCK_SPACE}
        beside={props.beside}
        list={false}
        floor={narrow ? PHONE_ZOOM : layout.frames.length > 0 ? TILES_ZOOM : READING_ZOOM}
        tall={layout.height}
      >
        {groups.map(drawGroup)}
      </Surface>
      {props.zoomSlot &&
        createPortal(
          <button
            type="button"
            className="cv-zoom"
            title="Vừa khung"
            onClick={() => move({ type: 'refit' })}
          >
            {Math.round(k * 100)}%
          </button>,
          props.zoomSlot,
        )}
    </div>
  );
}
