/**
 * BoardCanvas: the Board's agents and work on one pannable, zoomable ground (canvasModel says what
 * is on it, canvasLayout where). It knows no protocol: a press and a right click go to the shell.
 */

import {
  type CSSProperties,
  useCallback,
  useEffect,
  useMemo,
  useReducer,
  useRef,
  useSyncExternalStore,
} from 'react';

import type { ProjectTreeNode } from '../../../../core/src/messages.js';
import { type Camera, camera as moveCamera, START } from '../../orchestra/camera.js';
import { Surface } from '../../orchestra/Surface.js';
import type { AgentMenuRequest, AgentMenuSubject } from '../agentMenu.js';
import type { CompanyViewState } from '../companyState.js';
import { Icon } from '../components/Icon.js';
import { projectMenuContext } from '../projects/projectNodeTargets.js';
import { useAgentMenuGestures } from '../useAgentMenuGestures.js';
import {
  type Box,
  GROUP_HEAD,
  GROUP_PAD,
  layoutCanvas,
  type LayoutItem,
  NARROW_STAGE,
  REST_STRIP,
} from './canvasLayout.js';
import {
  type CanvasFace,
  type CanvasGroup,
  type CanvasItem,
  type CanvasWork,
  facesIn,
  menuSubjectOf,
} from './canvasModel.js';
import type { CanvasPrefs } from './canvasPrefs.js';
import { type ChildAction, ChildCard } from './ChildCard.js';
import { FaceCard, RestingFace, WorkCard } from './FaceCard.js';
import { useMotion } from './motion.js';

/** Room the message box covers at the foot of the canvas. */
const DOCK_SPACE = 116;
/** The top line and the message box: what of the window's height is not canvas. */
const FRAME_HEIGHT = 44 + DOCK_SPACE;
/** Fitting never shrinks the text below its own size: a crowded canvas is panned instead. */
const READING_ZOOM = 1;
/** Kept between an opened face and the edge of the window. */
const REVEAL_MARGIN = 48;
const REST_STEP = 34;

export interface BoardCanvasProps {
  groups: readonly CanvasGroup[];
  state: CompanyViewState;
  nodes: readonly ProjectTreeNode[];
  /** Cloud machines are there, so the menus offer cloud sessions. */
  cloud: boolean;
  /** The folder new work goes to; its project is marked while no agent is chosen. */
  targetPath: string | null;
  camera: CanvasPrefs['camera'];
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
  onChild: (id: string, jobId: string, action: ChildAction) => Promise<string>;
  readOnly: boolean;
}

const sizeOf = (item: CanvasItem, depth: number): LayoutItem['size'] => {
  if (item.kind === 'work') return 'work';
  if (item.face.subject.kind === 'conductor') return 'lead';
  if (item.face.job !== undefined) return 'child';
  return depth === 0 ? 'face' : 'sub';
};

const toLayout = (item: CanvasItem, depth = 0): LayoutItem => ({
  key: item.key,
  size: sizeOf(item, depth),
  children: item.children.map((child) => toLayout(child, depth + 1)),
  ...(item.kind === 'face' && item.band !== undefined ? { band: item.band } : {}),
});

/** Every item, a parent before its children, which is also the order Tab goes. */
const flat = (items: readonly CanvasItem[], depth = 0): { item: CanvasItem; depth: number }[] =>
  items.flatMap((item) => [{ item, depth }, ...flat(item.children, depth + 1)]);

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
  if (saved === null || saved.narrow !== window.innerWidth < NARROW_STAGE) return START;
  const { x, y, k } = saved;
  return { ...START, x, y, k, held: true, far: k < 0.6 };
}

function watchWindow(changed: () => void): () => void {
  window.addEventListener('resize', changed);
  return () => window.removeEventListener('resize', changed);
}

/**
 * The size the layout is made for: the window's, not the canvas's own, because a panel that opens
 * beside the canvas must not move every agent.
 */
function useStage() {
  const width = useSyncExternalStore(watchWindow, () => window.innerWidth);
  const height = useSyncExternalStore(watchWindow, () => window.innerHeight);
  return useMemo(() => ({ width, height: Math.max(1, height - FRAME_HEIGHT) }), [width, height]);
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
      {group.waiting > 0 && <span className="cv-waiting">{group.waiting} chờ bạn</span>}
      {(group.resting.length > 0 || unfolded) && (
        <button
          type="button"
          className="cv-tool"
          aria-expanded={unfolded}
          aria-label={
            unfolded ? 'Gập phiên đang nghỉ' : `Hiện ${group.resting.length} phiên đang nghỉ`
          }
          title={unfolded ? 'Gập phiên đang nghỉ' : 'Hiện phiên đang nghỉ'}
          onClick={() => onFold(group.id)}
        >
          <Icon name={unfolded ? 'chevron-up' : 'chevron-down'} />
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
  const forWork = group.moreWork > 0 ? 80 : 0;
  const room = Math.floor((width - 2 * GROUP_PAD - forWork) / REST_STEP);
  const shown =
    group.resting.length > room ? group.resting.slice(0, Math.max(1, room - 1)) : group.resting;
  const more = group.resting.length - shown.length;
  return (
    <div className="cv-strip" style={{ height: REST_STRIP }}>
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
          aria-label={`Hiện thêm ${more} phiên đang nghỉ`}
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

export function BoardCanvas(props: BoardCanvasProps) {
  const { groups, unfolded, targetPath, onCamera } = props;
  const [camera, move] = useReducer(moveCamera, props.camera, startCamera);
  const stage = useStage();
  const narrow = stage.width < NARROW_STAGE;
  const layout = useMemo(
    () =>
      layoutCanvas(
        groups.map((group) => ({
          id: group.id,
          strip: group.resting.length + group.moreWork > 0,
          items: group.items.map((item) => toLayout(item)),
        })),
        stage,
      ),
    [groups, stage],
  );
  const items = useMemo(() => groups.flatMap((group) => flat(group.items)), [groups]);
  const parents = useMemo(
    () =>
      new Map(
        items.flatMap(({ item }) => item.children.map((child) => [child.key, item.key] as const)),
      ),
    [items],
  );
  const world = useRef<HTMLDivElement>(null);
  useMotion(world, layout.items, parents);
  const hues = useMemo(
    () =>
      new Map(
        items.flatMap(({ item }) => (item.kind === 'face' ? [[item.key, item.face] as const] : [])),
      ),
    [items],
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
  useEffect(() => {
    const timer = window.setTimeout(() => onCamera(held ? { x, y, k, narrow } : null), 300);
    return () => window.clearTimeout(timer);
  }, [x, y, k, held, narrow, onCamera]);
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
  const chosen = items.find(({ item }) => item.kind === 'face' && item.face.selected)?.item.key;
  const chosenBox = chosen === undefined ? undefined : layout.items.get(chosen);
  const { width, height } = camera.size;
  // Before the first fit the camera is nowhere yet.
  const placed = camera.settled || held;
  useEffect(() => {
    if (chosenBox === undefined || width === 0 || !placed) return;
    const shift = (start: number, length: number, room: number) => {
      if (start < REVEAL_MARGIN) return REVEAL_MARGIN - start;
      return Math.min(0, Math.max(REVEAL_MARGIN - start, room - REVEAL_MARGIN - start - length));
    };
    const dx = shift(x + chosenBox.x * k, chosenBox.width * k, width);
    const dy = shift(y + chosenBox.y * k, chosenBox.height * k, height - DOCK_SPACE);
    if (dx !== 0 || dy !== 0) move({ type: 'pan', dx, dy });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only a new choice or a new window size moves the picture
  }, [chosen, width, height, placed]);

  const groupAt = (box: Box): CSSProperties => ({
    left: box.x,
    top: box.y,
    width: box.width,
    height: box.height,
  });
  // The slot is what moves: a card keeps its own place inside it.
  const drawSlot = (entry: { item: CanvasItem; depth: number }) => (
    <div key={entry.item.key} className="cv-slot" data-key={entry.item.key}>
      {drawItem(entry)}
    </div>
  );
  const drawItem = ({ item, depth }: { item: CanvasItem; depth: number }) => {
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
    const { job, subject, hue, selected } = item.face;
    if (job !== undefined && subject.kind === 'job')
      return (
        <ChildCard
          key={item.key}
          job={job}
          hue={hue}
          selected={selected}
          readOnly={props.readOnly}
          box={box}
          onOpen={() => openFace(item.face)}
          onAct={(action) => props.onChild(subject.id, subject.jobId, action)}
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
  return (
    <div ref={world} className="board-canvas" data-testid="board-canvas">
      <Surface
        camera={camera}
        move={move}
        box={{ width: layout.width, height: layout.height }}
        reserved={DOCK_SPACE}
        list={narrow}
        floor={READING_ZOOM}
      >
        {groups.map((group) => {
          const box = layout.groups.get(group.id);
          if (box === undefined) return null;
          const target = targetPath !== null && group.folderPath === targetPath;
          return (
            <section
              key={group.id}
              className="cv-group"
              style={groupAt(box)}
              aria-label={group.name}
              data-target={target && chosen === undefined}
            >
              <div style={{ height: GROUP_HEAD }}>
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
              {/* The world's own places, seen from this corner of it: a project's agents are read, and
                  reached with Tab, inside their project. */}
              <div className="cv-family" style={{ left: -box.x, top: -box.y }}>
                {layout.bands
                  .filter((band) => band.group === group.id)
                  .map((band) => (
                    <div key={band.key} className="cv-band" style={groupAt(band.box)}>
                      <span>{band.name}</span>
                    </div>
                  ))}
                <svg className="cv-edges" aria-hidden="true">
                  {layout.edges
                    .filter((edge) => layout.groupOf.get(edge.to) === group.id)
                    .map((edge) => {
                      const child = hues.get(edge.to);
                      return (
                        <path
                          key={edge.to}
                          data-wire={edge.to}
                          d={edge.path}
                          data-live={child?.mood === 'work'}
                          style={{ '--face-hue': child?.hue ?? 0 } as CSSProperties}
                          className={child === undefined ? 'cv-edge' : 'cv-edge cv-edge--face'}
                        />
                      );
                    })}
                </svg>
                {flat(group.items).map(drawSlot)}
              </div>
              {group.resting.length + group.moreWork > 0 && (
                <RestingStrip
                  group={group}
                  width={box.width}
                  menus={menus}
                  props={{ ...props, onFace: openFace }}
                />
              )}
            </section>
          );
        })}
      </Surface>
    </div>
  );
}
