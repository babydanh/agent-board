/**
 * CanvasShell: the Board drawn as a canvas. The logic is useBoardShell, the same as BoardShell's,
 * and every panel, page and dialog is the Board's own part; this file is only the new frame.
 */

import './canvas.css';
import './tiles.css';

import {
  type ReactElement,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from 'react';

import type { ProjectTreeNode } from '../../../../core/src/messages.js';
import type {
  Orchestra,
  OrchestraDeskItem,
  OrchestraJob,
  OrchestraJobTotal,
} from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { ClientContext } from '../../orchestra/hooks.js';
import type { CompanyClient } from '../companyClient.js';
import { BoardTopBar } from '../components/BoardTopBar.js';
import type { LaneExtra } from '../components/CompanyBoard.js';
import { Icon } from '../components/Icon.js';
import {
  ShellBoard,
  ShellComposer,
  ShellDialogs,
  ShellDrawer,
  ShellNotices,
  ShellPageView,
  ShellRail,
  ShellSidebar,
} from '../components/ShellParts.js';
import { TerminalPreviewProvider } from '../components/TerminalPreview.js';
import { IS_MAC, useBoardShell } from '../components/useBoardShell.js';
import { cloudNodeId } from '../fleet/cloudNodes.js';
import { aimAtFolder } from '../folderPick.js';
import { focusFolder } from '../folderView.js';
import { readDismissed, withoutDismissed } from '../projects/dismissedSessions.js';
import { faceIds, FaceIdsContext } from '../projects/faceIds.js';
import { findShortcutId } from '../shortcuts.js';
import { isTypingTarget } from '../sidebarPrefs.js';
import { useMediaQuery } from '../useMediaQuery.js';
import { type Asked, BoardCanvas, type Finding, NARROW_WINDOW } from './BoardCanvas.js';
import {
  asksForChanges,
  asksOutOfSight,
  buildCanvas,
  type CanvasFace,
  type CanvasGroup,
  type CanvasWork,
  conductorFaceId,
  conductorOf,
  facesIn,
  leadFirst,
  ledFirst,
  panelProjects,
  shownProject,
  spokenGroups,
  TREE_GROUP_ID,
} from './canvasModel.js';
import { type CanvasPrefs, keepAwake, readCanvasPrefs, writeCanvasPrefs } from './canvasPrefs.js';
import { CanvasRail } from './CanvasRail.js';
import { sameCanvasState } from './canvasSame.js';
import { CanvasTools, type Tool } from './CanvasTools.js';
import { ChangeTotals } from './ChangeTotals.js';
import type { ChildAction } from './ChildCard.js';
import { childRequest } from './childRequest.js';
import { conductorCards } from './conductorCards.js';
import { ConductorDock } from './ConductorDock.js';
import { ConductorJobCard } from './ConductorJobCard.js';
import { ConductorPane } from './ConductorPane.js';
import { type ConductorTarget, useConductors } from './conductors.js';
import { DeskPage } from './DeskPage.js';
import { Desk } from './deskQueue.js';
import { type PartRef } from './factory.js';
import { FactoryPage, type FactoryPageProps } from './FactoryPage.js';
import { keyUnderDesk, leavesDesk } from './leaveDesk.js';
import { MoveIn } from './MoveIn.js';
import { useNews } from './news.js';
import { NewSession } from './NewSession.js';
import { PlanPanel } from './PlanPanel.js';
import { type PlanReasons, withReasons } from './planRows.js';
import { RouteProvider } from './routeContext.js';
import { Settings } from './Settings.js';
import { SidePanel } from './SidePanel.js';
import { SignInNote } from './SignInNote.js';
import { TaskPanel } from './TaskPanel.js';
import type { Task } from './tasks.js';
import { TextWall } from './TextWall.js';
import { Tidy } from './Tidy.js';
import { TraceView } from './TraceView.js';
import { projectFolders } from './tree/treeRepos.js';

const AWAKE_CHECK_MS = 60_000;

const LIVE_MOODS: readonly CanvasFace['mood'][] = ['work', 'waiting', 'error', 'done'];

/** The agents that worked a moment ago, so one that just finished does not fold away at once. */
function useAwake() {
  const [seen, setSeen] = useState<ReadonlyMap<string, number>>(() => new Map());
  const live = useRef<readonly string[]>([]);
  const refresh = useCallback(
    () =>
      setSeen((old) => {
        const next = keepAwake(old, live.current, Date.now());
        const same = next.size === old.size && [...next.keys()].every((id) => old.has(id));
        // A live agent is in sight anyway: only who is in the map is worth a render.
        return same ? old : next;
      }),
    [],
  );
  useEffect(() => {
    const timer = window.setInterval(() => {
      setSeen((old) => keepAwake(old, live.current, Date.now()));
    }, AWAKE_CHECK_MS);
    return () => window.clearInterval(timer);
  }, []);
  const awake = useMemo(() => new Set(seen.keys()), [seen]);
  const note = useCallback(
    (faces: readonly CanvasFace[]) => {
      live.current = faces.filter((face) => LIVE_MOODS.includes(face.mood)).map((face) => face.id);
      refresh();
    },
    [refresh],
  );
  return { awake, note };
}

/** What the desk opens over and leaves behind: the first screen, or the terminals. */
type Ground = 'factory' | 'canvas';
const isGround = (view: CanvasPrefs['view']): view is Ground =>
  view === 'factory' || view === 'canvas';

const NOTHING: readonly OrchestraDeskItem[] = [];

/** Reads the queue itself: a word typed at the desk then draws the factory alone, not the shell. */
function Factory({ desk, loaded, ...props }: FactoryPageProps & { desk: Desk; loaded: boolean }) {
  const entries = useSyncExternalStore(desk.subscribe, desk.getEntries);
  return <FactoryPage {...props} entries={loaded && !props.readOnly ? entries : undefined} />;
}

/** What waits for the user, followed for as long as the app is open: its count is always shown. */
function useDesk(client: OrchestraClient, orchestras: readonly Orchestra[], wanted: boolean) {
  const [desk] = useState(() => new Desk(client));
  const [items, setItems] = useState<readonly OrchestraDeskItem[]>();
  const [trouble, setTrouble] = useState('');
  useEffect(() => {
    if (!wanted) return;
    return client.open(
      'desk',
      {},
      (data) => {
        setItems(data.items);
        setTrouble('');
      },
      (why) => setTrouble(why ?? 'Bàn trả lời đã ngắt. Tải lại trang để mở lại.'),
    );
  }, [client, wanted]);
  useEffect(() => {
    if (wanted) desk.push(items ?? NOTHING, orchestras, items !== undefined);
  }, [desk, items, orchestras, wanted]);
  const waits = useSyncExternalStore(desk.subscribe, desk.getCount);
  const asked = useSyncExternalStore(desk.subscribe, desk.getAsked);
  const shown = useSyncExternalStore(desk.subscribe, desk.getShown);
  const fresh = useSyncExternalStore(desk.subscribe, desk.getFresh);
  const state = { desk, loaded: items !== undefined, trouble };
  return { state, waits, asked, shown, fresh };
}

/** The cards each item may stand on: the part, whose it is, and the project above it. */
function askedOn(asked: string, parents: ReadonlyMap<string, string>): Asked[] {
  const list = JSON.parse(asked) as [id: string, owner: string, jobId: string | null][];
  return list.map(([id, owner, jobId]) => {
    const above = parents.get(owner);
    return {
      id,
      keys: [
        ...(jobId === null ? [] : [conductorFaceId(owner, jobId)]),
        conductorFaceId(owner),
        ...(above === undefined ? [] : [conductorFaceId(above)]),
      ],
    };
  });
}

/** The projects a new session can be started in: the Board's, then the conductors'. */
function sessionFolders(
  nodes: readonly ProjectTreeNode[],
  orchestras: readonly Orchestra[],
): string[] {
  const projects = nodes.flatMap((node) =>
    node.kind === 'project' && node.path !== undefined ? [node.path] : [],
  );
  return [...new Set([...projects, ...projectFolders(orchestras)])];
}

/** Room for the desk beside the canvas. */
const WIDE = `(min-width: ${NARROW_WINDOW}px)`;
/** The desk and the conductors' panel, with some canvas left between them. */
const ROOM_FOR_BOTH = 1500;
/** The desk on the canvas and its margins; its width is in desk.css. */
const DESK_SPACE = 432;
/** The open plan and its margins. */
const PLAN_SPACE = 376;
/** The width of the list of work and its margins. */
const TASKS_SPACE = 396;

export function CanvasShell({ client }: { client: CompanyClient }) {
  const shell = useBoardShell(client, true);
  const {
    state,
    activePage,
    treeNodes,
    opened,
    selectedSessionId,
    selectedPaneId,
    selectedProjectId,
    setSelectedProjectId,
    sidebar,
    sidebarCollapsed,
    toggleSidebar,
    dismissSheet,
    cloudRequest,
    fleetAvailable,
    mode,
    boardAreaRef,
    subject,
  } = shell;
  const [prefs, setPrefs] = useState<CanvasPrefs>(() => {
    const kept = readCanvasPrefs();
    // With room for it the desk opens on the canvas; the page of its own is asked for each time.
    const fits = kept.view === 'desk' && window.innerWidth >= NARROW_WINDOW;
    return fits ? { ...kept, view: 'factory', desk: true } : kept;
  });
  const [ground, setGround] = useState<Ground>(isGround(prefs.view) ? prefs.view : 'factory');
  if (isGround(prefs.view) && prefs.view !== ground) setGround(prefs.view);
  useEffect(() => writeCanvasPrefs(prefs), [prefs]);
  const { awake, note } = useAwake();
  const { client: conductorClient, available, orchestras } = useConductors();
  const [conductor, setConductor] = useState<ConductorTarget | null>(null);
  // On a wide window the head's panel is there from the start, unless the user closed it.
  const [greeted, setGreeted] = useState(false);
  const headId = orchestras.find((one) => one.role === 'lead')?.id;
  if (!greeted && headId !== undefined) {
    setGreeted(true);
    const room = prefs.desk ? ROOM_FOR_BOTH : NARROW_WINDOW;
    // The list of work tells the same, and leaves the canvas its room.
    if (prefs.panel && !prefs.tasks && window.innerWidth >= room) setConductor({ id: headId });
  }
  const closePanel = () => {
    setConductor(null);
    setPrefs((old) => ({ ...old, panel: false }));
  };
  /** The part that is open in the factory's drawer. */
  const [part, setPart] = useState<PartRef | null>(null);
  const [why, setWhy] = useState<PlanReasons | null>(null);
  // A shared link only looks: it has no desk and no trace.
  const mayAct =
    available && conductorClient.getState().ready && !conductorClient.getState().readOnly;
  const {
    state: deskState,
    waits,
    asked: askedText,
    shown: deskShown,
    fresh: freshPages,
  } = useDesk(conductorClient, orchestras, mayAct);
  const parentsText = orchestras.map((one) => `${one.id} ${one.parent ?? ''}`).join('\n');
  const asked = useMemo(() => {
    const pairs = parentsText.split('\n').map((line) => line.split(' ') as [string, string]);
    return askedOn(askedText, new Map(pairs.filter(([, above]) => above)));
  }, [askedText, parentsText]);
  /** Goes up each time the user asks for the tile of what is open at the desk. */
  const [deskRound, setDeskRound] = useState(0);
  const findAsker = useCallback(() => setDeskRound((round) => round + 1), []);
  const wide = useMediaQuery(WIDE);
  const roomForBoth = useMediaQuery(`(min-width: ${ROOM_FOR_BOTH}px)`);
  /** The tile looked for from the list of work. */
  const [finding, setFinding] = useState<Finding>();
  const found = useRef<string>(undefined);
  const find = useCallback(({ at, since }: Task, under: string) => {
    // A closed branch has no tile to go to.
    setPrefs((old) =>
      old.unfolded.includes(under) ? old : { ...old, unfolded: [...old.unfolded, under] },
    );
    setFinding((old) => ({ key: at, under, since, round: (old?.round ?? 0) + 1 }));
  }, []);
  const [totals, setTotals] = useState<readonly OrchestraJobTotal[]>([]);
  const counts = asksForChanges(orchestras);
  const told = useMemo(() => withReasons(orchestras, why), [orchestras, why]);
  // One window at a time.
  const [dialog, setDialog] = useState<'new' | 'settings' | 'tidy' | 'moveIn' | 'trace' | null>(
    null,
  );
  // Typing in the message box makes a new state too: only what the canvas shows may redraw it.
  const [drawn, setDrawn] = useState(state);
  if (drawn !== state && !sameCanvasState(drawn, state)) setDrawn(state);
  // One panel at a time: what the Board opens takes the place of the conductors' pane.
  if (conductor !== null && subject !== null) setConductor(null);

  const nodes = useMemo(() => withoutDismissed(treeNodes, readDismissed()), [treeNodes]);
  const project = shownProject(selectedProjectId, treeNodes);
  const unfolded = useMemo(() => new Set(prefs.unfolded), [prefs.unfolded]);
  const sessionId =
    opened?.kind === 'cloud' ? cloudNodeId(opened.machine, opened.session) : selectedSessionId;
  // Every project: the panel lists them all, also while one alone is drawn.
  const input = useMemo(
    () => ({
      state: drawn,
      nodes,
      conductors: told,
      totals,
      conductorOpen:
        conductor === null || conductor === 'all'
          ? null
          : conductorFaceId(conductor.id, conductor.jobId),
      unfolded,
      awake,
      selection: { sessionId, paneId: selectedPaneId },
    }),
    [drawn, nodes, told, totals, conductor, unfolded, awake, sessionId, selectedPaneId],
  );
  const every = useMemo(() => buildCanvas(input), [input]);
  // Under a head everything is one tree; the list and one project alone need them side by side.
  const apart = useMemo(
    () => (every[0]?.id === TREE_GROUP_ID ? buildCanvas({ ...input, apart: true }) : every),
    [every, input],
  );
  const groups = useMemo(
    () =>
      project === null ? every : apart.filter((group) => (group.project ?? group.id) === project),
    [every, apart, project],
  );
  const projects = useMemo(() => panelProjects(apart, treeNodes), [apart, treeNodes]);
  useEffect(() => note(groups.flatMap((group) => facesIn(group.items))), [groups, note]);

  // A cloud session is asked for in a box under its folder in the list, so the list has to be open.
  const requestToken = cloudRequest?.token;
  useEffect(() => {
    if (requestToken !== undefined && sidebarCollapsed) toggleSidebar();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once per request
  }, [requestToken]);

  // The shell's functions are new on every render; the cards are memoised, so they get stable ones.
  const latest = useRef(shell);
  useEffect(() => {
    latest.current = shell;
  });
  const openConductor = useCallback(
    (target: ConductorTarget) => {
      latest.current.closeDrawer();
      setConductor(target);
      setPart(null);
      setPrefs((old) => ({
        ...old,
        panel: true,
        // The whole-page desk covers the panes; every other view shows them.
        view: old.view === 'desk' ? ground : old.view,
        desk: old.desk && window.innerWidth >= ROOM_FOR_BOTH,
      }));
    },
    [ground],
  );
  const openFace = useCallback(
    (face: CanvasFace) => {
      const { subject: target } = face;
      const { openHerdr, openSleeping, openProjectSession, selectSession } = latest.current;
      switch (target.kind) {
        case 'node':
          return openProjectSession(
            target.node,
            target.folderPath === undefined ? {} : { folderPath: target.folderPath },
          );
        case 'herdr':
          return openHerdr(target.paneId);
        case 'sleeping':
          return openSleeping(target.paneId);
        case 'session':
          return selectSession(target.sessionId);
        case 'conductor':
          return openConductor({ id: target.id });
        case 'job':
          return openConductor({ id: target.id, jobId: target.jobId });
      }
    },
    [openConductor],
  );
  const actOnChild = useCallback(
    async (id: string, job: OrchestraJob, action: ChildAction) => {
      const result = await childRequest(conductorClient, id, job, action);
      return result.ok ? '' : (result.message ?? '');
    },
    [conductorClient],
  );
  /** What is over leaves the list; one press too many is answered by the server. */
  const forget = (id: string, jobId?: string) =>
    void conductorClient.send({ type: 'forgetJob', id, ...(jobId === undefined ? {} : { jobId }) });
  const drop = (id: string, jobId: string) =>
    void conductorClient.send({ type: 'stopJob', id, jobId });
  /** Stops every child of a conductor: the button sits next to "+", so it asks first. */
  const halt = async (id: string) => {
    if (
      !window.confirm(
        'Tắt cả đàn? Mọi con đang chạy hoặc đang chờ sẽ dừng, kế hoạch chưa duyệt bị bỏ.',
      )
    )
      return;
    const result = await conductorClient.send({ type: 'stop', id });
    if (!result.ok) window.alert(result.message ?? 'Chưa tắt được.');
  };
  const openWork = useCallback(({ subject: target }: CanvasWork) => {
    const { openWorkItemCard, selectTask, selectSquad, selectSession } = latest.current;
    switch (target.kind) {
      case 'workItem':
        return openWorkItemCard({ id: target.id, workspacePath: target.workspacePath });
      case 'task':
        return selectTask(target.taskId);
      case 'squad':
        return selectSquad({ runId: target.runId, workspacePath: target.workspacePath });
      case 'plan':
        return selectSession(target.sessionId);
    }
  }, []);
  const [fullBox, setFullBox] = useState(false);
  const [aimed, setAimed] = useState('');
  /** A project's name aims the message box at its folder, with no agent chosen. */
  const aimAt = useCallback(
    (group: CanvasGroup) => {
      latest.current.closeDrawer();
      setConductor(null);
      setAimed(group.id);
      setFullBox(false);
      if (group.folderPath !== null) aimAtFolder(client, client.getState(), group.folderPath);
    },
    [client],
  );
  const fold = useCallback(
    (id: string) =>
      setPrefs((old) => ({
        ...old,
        unfolded: old.unfolded.includes(id)
          ? old.unfolded.filter((entry) => entry !== id)
          : [...old.unfolded, id],
      })),
    [],
  );
  const keepCamera = useCallback(
    (camera: CanvasPrefs['camera']) => setPrefs((old) => ({ ...old, camera })),
    [],
  );

  const chooseProject = (id: string) => {
    setSelectedProjectId(id === '' ? null : id);
    const node = treeNodes.find((entry) => entry.id === id);
    if (id === '' || node?.path === undefined) return client.setViewMode('all');
    client.openWorkspace(node.path);
  };
  // A folder only a conductor knows is no Project of the tree: it takes the message box's aim.
  const pickProject = (id: string) => {
    if (treeNodes.some((node) => node.id === id)) return chooseProject(project === id ? '' : id);
    const group = apart.find((one) => one.id === id);
    if (group) aimAt(group);
  };
  const working = groups.reduce((sum, group) => sum + group.working, 0);
  const waiting = groups
    .flatMap((group) => facesIn(group.items))
    .filter((face) => face.mood === 'waiting');
  const nextWaiting =
    waiting[(waiting.findIndex((face) => face.selected) + 1) % Math.max(1, waiting.length)];
  // Waiting, but no question of a conductor: not answered at the desk.
  const elsewhere = waiting.find((face) => face.subject.kind !== 'conductor');
  /** Sessions of the user's own: neither the factory nor the desk knows of them. */
  const ownWaiting = waiting.filter(
    ({ subject: { kind } }) => kind !== 'conductor' && kind !== 'job',
  );

  const jobCards = useMemo(() => {
    const open =
      conductor === null || conductor === 'all'
        ? null
        : conductorFaceId(conductor.id, conductor.jobId);
    const lanes: Record<string, ReactElement[]> = {};
    for (const card of conductorCards(orchestras))
      (lanes[card.lane] ??= []).push(
        <ConductorJobCard
          key={card.key}
          card={card}
          client={conductorClient}
          orchestras={orchestras}
          open={open === conductorFaceId(card.conductor.id, card.job?.id)}
          onOpen={openConductor}
        />,
      );
    return lanes satisfies LaneExtra;
  }, [orchestras, conductor, conductorClient, openConductor]);

  const faces = useMemo(() => faceIds(treeNodes), [treeNodes]);
  const boardPage = activePage === 'board' || activePage === 'ledger';
  const onDesk = activePage === 'board' && prefs.view === 'desk' && mayAct;
  const onWall = activePage === 'board' && prefs.view === 'text' && available;
  const onFactory = activePage === 'board' && prefs.view === 'factory' && available;
  // The canvas until it is known that there are conductors.
  const onCanvas =
    activePage === 'board' && prefs.view !== 'kanban' && !onWall && !onDesk && !onFactory;
  // The Board's own keys for the list and the files. Heard first: open out of sight, it stays open.
  useEffect(() => {
    if (!onDesk) return;
    const press = (event: KeyboardEvent) => {
      const target = event.target instanceof HTMLElement ? event.target : null;
      const id = findShortcutId(event, { typing: isTypingTarget(target), groups: ['board'] });
      const under = keyUnderDesk(id, latest.current);
      if (!under) return;
      setPrefs((old) => ({ ...old, view: ground }));
      if (under === 'opens') return;
      event.preventDefault();
      event.stopImmediatePropagation();
    };
    window.addEventListener('keydown', press, true);
    return () => window.removeEventListener('keydown', press, true);
  }, [onDesk, ground]);
  const deskBeside = (onCanvas || onFactory) && prefs.desk && wide && mayAct;
  const showChild = useCallback(
    (id: string, jobId: string) => {
      setPrefs((old) => ({ ...old, view: 'canvas' }));
      openConductor({ id, jobId });
    },
    [openConductor],
  );
  /** On the canvas beside who asks; a narrow window has a page for it. */
  const openDesk = useCallback(
    (id?: string) => {
      if (id !== undefined) deskState.desk.show(id);
      const room = window.innerWidth;
      findAsker();
      setPart(null);
      if (room >= NARROW_WINDOW && room < ROOM_FOR_BOTH) setConductor(null);
      setPrefs((old) =>
        room >= NARROW_WINDOW ? { ...old, desk: true, view: ground } : { ...old, view: 'desk' },
      );
    },
    [deskState.desk, findAsker, ground],
  );
  // A page that has just been made opens by itself: beside the canvas, which keeps the keyboard.
  const [openedPages, setOpenedPages] = useState(0);
  if (openedPages !== freshPages) {
    setOpenedPages(freshPages);
    const room = window.innerWidth;
    // It does not take away the box somebody writes in: the count says that something waits.
    const writes = document.activeElement?.matches('.cv-fx-drawer input') ?? false;
    if (room >= NARROW_WINDOW && !onDesk && !writes) {
      if (room < ROOM_FOR_BOTH) setConductor(null);
      setPart(null);
      setPrefs((old) => ({ ...old, desk: true, view: ground }));
    }
  }
  // Beside the canvas it goes with the last answer; opened by hand with nothing there, it stays.
  const allAnswered = deskState.loaded && deskShown === undefined;
  const [wasAnswered, setWasAnswered] = useState(allAnswered);
  if (wasAnswered !== allAnswered) {
    setWasAnswered(allAnswered);
    if (allAnswered && prefs.desk && deskState.desk.getState().unsent === 0)
      setPrefs((old) => ({ ...old, desk: false }));
  }
  const setView = (view: CanvasPrefs['view']) => {
    if (view !== 'desk') setPrefs((old) => ({ ...old, view }));
    else if (deskBeside) setPrefs((old) => ({ ...old, desk: false }));
    else openDesk();
  };
  /** A part and what the desk shows stand at the same place: one at a time. */
  const openPart = useCallback((ref: PartRef | null) => {
    setPart(ref);
    if (ref === null) return;
    setConductor(null);
    setPrefs((old) => ({ ...old, desk: false }));
  }, []);
  const showSession = (task: Task, under: string) => {
    setPart(null);
    setPrefs((old) => ({ ...old, view: 'canvas' }));
    find(task, under);
  };
  /** Whose trace is shown; without an id, everybody's. */
  const [traced, setTraced] = useState<string>();
  const tracedOne = orchestras.find((one) => one.id === traced);
  const openTrace = (id?: string) => {
    setTraced(id);
    setDialog('trace');
  };
  // One plan at a time; the next shows when this one is answered. An open desk has them all.
  const planned = deskBeside ? undefined : orchestras.find((one) => one.plan !== undefined);
  /** The desk and a plan wait for the user: they go before the list, which comes back after them. */
  const tasksFit = onCanvas && wide && available && (conductor === null || roomForBoth);

  // The bar at the top shows how large the picture is; the canvas draws it there.
  const [zoomSlot, setZoomSlot] = useState<HTMLElement | null>(null);
  const [sideOpen, setSideOpen] = useState(false);
  const keepMoved = useCallback(
    (moved: CanvasPrefs['moved']) => setPrefs((old) => ({ ...old, moved })),
    [],
  );

  // With no session chosen the canvas writes to a conductor of what it shows.
  useNews(orchestras, prefs.notify);
  // The plan closed without an answer; it waits under a button.
  const [shut, setShut] = useState('');
  // A new array only when the order can differ: the canvas lays everything out again on one.
  const tasksBeside =
    prefs.tasks && tasksFit && !deskBeside && (!planned || planned.plan!.planId === shut);
  const awaited = planned?.plan?.planId === shut ? undefined : planned?.folder;
  const ordered = useMemo(() => leadFirst(ledFirst(groups), awaited), [groups, awaited]);
  const chosenSession =
    selectedSessionId !== null || selectedPaneId !== null || shell.cloudTarget !== undefined;
  /** The project chosen in the bar, as the conductors that stand in it. */
  const chosenLeads = useMemo(() => {
    if (project === null) return undefined;
    const subjects = groups.flatMap((group) => facesIn(group.items)).map((face) => face.subject);
    return new Set(subjects.flatMap((one) => (one.kind === 'conductor' ? [one.id] : [])));
  }, [groups, project]);
  const giveTo = headId ?? orchestras.find((one) => one.role !== 'worker')?.id;
  const spokenTo =
    fullBox || chosenSession || !available || conductorClient.getState().readOnly
      ? undefined
      : conductorOf(spokenGroups(groups, aimed), orchestras);

  const writeTo = (id: string) =>
    document.querySelector<HTMLElement>(`[data-key="${conductorFaceId(id)}"] input`)?.focus();
  const rearranged = Object.keys(prefs.moved).length > 0;
  const tools: Tool[][] = [
    [
      ...(spokenTo
        ? [
            {
              label: `Giao việc cho ${spokenTo.name}`,
              icon: 'pencil' as const,
              run: () => writeTo(spokenTo.id),
            },
            {
              label: `Vết của ${spokenTo.name}`,
              icon: 'file-text' as const,
              run: () => openTrace(spokenTo.id),
            },
          ]
        : []),
      {
        label: 'Bàn trả lời',
        icon: 'help',
        count: waits,
        run: () => openDesk(),
      },
      {
        label: 'Danh sách việc',
        icon: 'list',
        pressed: tasksBeside,
        run: () => {
          // Opened, it takes the place of what stands there.
          if (!tasksBeside && !roomForBoth) setConductor(null);
          setPrefs((old) => ({ ...old, tasks: !tasksBeside, desk: tasksBeside && old.desk }));
        },
      },
    ],
    [
      { label: 'Phiên mới', icon: 'terminal', run: () => setDialog('new') },
      ...(available && !conductorClient.getState().readOnly
        ? [{ label: 'Đưa cmd vào', icon: 'plug' as const, run: () => setDialog('moveIn') }]
        : []),
      { label: 'Nhạc trưởng', icon: 'music', run: () => openConductor('all') },
      { label: 'Nhắn phiên khác', icon: 'send', run: () => setFullBox(true) },
      { label: 'Tìm', icon: 'search', run: () => shell.setPaletteOpen(true) },
    ],
    [
      {
        label: 'Dự án và máy',
        icon: 'cloud',
        pressed: sideOpen,
        run: () => setSideOpen((open) => !open),
      },
      { label: 'Cây git', icon: 'git-branch', run: () => shell.selectPage('ledger') },
      {
        label: 'Bảng việc',
        icon: 'columns',
        run: () => setPrefs((old) => ({ ...old, view: 'kanban' })),
      },
    ],
    [
      ...(rearranged
        ? [{ label: 'Xếp lại các ô', icon: 'layers' as const, run: () => keepMoved({}) }]
        : []),
      { label: 'Dọn', icon: 'archive', run: () => setDialog('tidy') },
    ],
  ];

  const deskPage = (
    <DeskPage
      {...deskState}
      orchestras={orchestras}
      beside={deskBeside}
      // The factory has no tiles to go to.
      onFind={onFactory ? undefined : findAsker}
      onBeside={
        wide
          ? () => {
              if (window.innerWidth < ROOM_FOR_BOTH) setConductor(null);
              setPrefs((old) => ({
                ...old,
                desk: onDesk,
                view: onDesk ? ground : 'desk',
              }));
            }
          : undefined
      }
      onClose={() => setPrefs((old) => ({ ...old, desk: false, view: onDesk ? ground : old.view }))}
      onElsewhere={
        elsewhere && onDesk
          ? () => {
              setView('canvas');
              openFace(elsewhere);
            }
          : undefined
      }
      onReasons={setWhy}
    />
  );

  return (
    <FaceIdsContext value={faces}>
      {counts && <ChangeTotals client={conductorClient} onTotals={setTotals} />}
      <div className="company-ui company-shell-root cv-shell" data-testid="company-workspace">
        <CanvasRail
          shell={shell}
          view={prefs.view}
          onView={setView}
          conductors={
            available
              ? {
                  open: conductor !== null,
                  desk: mayAct ? waits : null,
                  deskOpen: deskBeside,
                  onTrace: () => openTrace(),
                  onToggle: () => (conductor === null ? openConductor('all') : closePanel()),
                  onSettings: () => setDialog('settings'),
                }
              : null
          }
        />
        {onDesk && deskPage}
        <div className="cv-main" hidden={onDesk}>
          {onDesk ? null : boardPage ? (
            <>
              {/* The page of all children and the tree have their own bar. */}
              <header
                className="cv-top"
                data-canvas={onCanvas || onFactory}
                hidden={onWall || shell.ledgerShown}
              >
                {onCanvas && (
                  <button
                    type="button"
                    className="cv-side-toggle"
                    title="Dự án và máy"
                    aria-label="Dự án và máy"
                    aria-expanded={sideOpen}
                    onClick={() => setSideOpen((open) => !open)}
                  >
                    <Icon name="menu" />
                  </button>
                )}
                <select
                  className="cv-project"
                  aria-label="Dự án"
                  value={project ?? ''}
                  onChange={(event) => chooseProject(event.target.value)}
                >
                  <option value="">Tất cả dự án</option>
                  {treeNodes
                    .filter((node) => node.kind === 'project')
                    .map((node) => (
                      <option key={node.id} value={node.id}>
                        {node.name}
                      </option>
                    ))}
                </select>
                {/* The factory says both itself, in words. */}
                {!onFactory && <span className="cv-count">{working} đang chạy</span>}
                {onFactory && ownWaiting.length > 0 && (
                  <button
                    type="button"
                    className="cv-next"
                    aria-label={`${ownWaiting.length} phiên riêng chờ bạn, mở phiên đầu`}
                    onClick={() => openFace(ownWaiting[0])}
                  >
                    {ownWaiting.length} <span>phiên riêng chờ bạn</span>
                  </button>
                )}
                {!onFactory && (nextWaiting !== undefined || waits > 0) && (
                  <button
                    type="button"
                    className="cv-next"
                    // Says the number it shows.
                    aria-label={`${Math.max(waiting.length, waits)} chờ bạn, ${
                      waits > 0 ? 'mở Bàn trả lời' : 'mở phiên kế tiếp'
                    }`}
                    // What conductors ask is answered at the desk; else to the next one waiting.
                    onClick={() => (waits > 0 ? openDesk() : nextWaiting && openFace(nextWaiting))}
                  >
                    {Math.max(waiting.length, waits)} <span>chờ bạn</span>
                  </button>
                )}
                <span className="min-w-0 flex-1" />
                {onCanvas && <span ref={setZoomSlot} />}
                {onFactory && mayAct && giveTo !== undefined ? (
                  <button
                    type="button"
                    className="cv-new"
                    onClick={() => openConductor({ id: giveTo })}
                  >
                    Giao việc
                  </button>
                ) : (
                  available &&
                  !conductorClient.getState().readOnly && (
                    <>
                      <button type="button" className="cv-tidy" onClick={() => setDialog('tidy')}>
                        Dọn
                      </button>
                      <button
                        type="button"
                        className="cv-new"
                        aria-label="Phiên mới"
                        onClick={() => setDialog('new')}
                      >
                        + <span>Phiên mới</span>
                      </button>
                    </>
                  )
                )}
                <BoardTopBar
                  chatInMenu={available}
                  state={state}
                  client={client}
                  sidebarCollapsed={sidebarCollapsed}
                  mode={mode}
                  onToggleSidebar={toggleSidebar}
                  filesOpen={opened?.kind === 'files'}
                  onToggleFiles={shell.toggleFiles}
                  ledgerAvailable={shell.ledgerAvailable}
                  ledgerOpen={shell.ledgerShown}
                  onToggleLedger={shell.toggleActiveLedgerPage}
                  isMac={IS_MAC}
                  onOpenPalette={() => shell.setPaletteOpen(true)}
                  onOpenShortcuts={() => shell.setShortcutsOpen(true)}
                  onOpenRoles={() => shell.setRolesOpen(true)}
                  onOpenUsage={() => shell.selectPage('usage')}
                  inHeader
                />
              </header>
              {available && <SignInNote client={conductorClient} />}
              {/* Who asks is on the canvas, in its lane, and in the count above. */}
              <ShellNotices
                client={client}
                shell={shell}
                asks={!onCanvas || asksOutOfSight(shell.pendingQuestions, waiting)}
              />
              <TerminalPreviewProvider
                client={client}
                state={state}
                drawerSubject={subject}
                boardAreaRef={boardAreaRef}
              >
                <div ref={boardAreaRef} className="relative flex min-h-0 flex-1 overflow-hidden">
                  {(sidebar === 'overlay' || sidebar === 'sheet') && (
                    <button
                      type="button"
                      aria-label="Đóng danh sách phiên"
                      onClick={sidebar === 'sheet' ? dismissSheet : toggleSidebar}
                      className="absolute inset-0 z-20 cursor-default bg-black/40"
                    />
                  )}
                  {/* On the canvas the faces themselves are this row. */}
                  {sidebar === 'rail' &&
                    !onCanvas &&
                    !onFactory &&
                    !onWall &&
                    !shell.ledgerShown && <ShellRail shell={shell} />}
                  {(sidebar === 'docked' || sidebar === 'overlay' || sidebar === 'sheet') && (
                    <ShellSidebar client={client} shell={shell} presentation={sidebar} />
                  )}
                  <div className="relative flex min-w-0 flex-1 flex-col">
                    {onWall ? (
                      <TextWall
                        client={conductorClient}
                        orchestras={orchestras}
                        onShow={showChild}
                      />
                    ) : onFactory ? (
                      <RouteProvider client={mayAct ? conductorClient : null}>
                        <ClientContext value={conductorClient}>
                          <Factory
                            desk={deskState.desk}
                            loaded={deskState.loaded}
                            trouble={mayAct ? deskState.trouble : undefined}
                            beside={deskBeside ? DESK_SPACE : undefined}
                            orchestras={orchestras}
                            only={chosenLeads}
                            onAnswer={mayAct ? openDesk : undefined}
                            opened={part}
                            onOpenPart={openPart}
                            onSession={showSession}
                            readOnly={!mayAct}
                          />
                        </ClientContext>
                        {deskBeside && deskPage}
                      </RouteProvider>
                    ) : onCanvas ? (
                      <>
                        <RouteProvider
                          client={
                            available && !conductorClient.getState().readOnly
                              ? conductorClient
                              : null
                          }
                        >
                          <div className="cv-board" data-side={sideOpen}>
                            <SidePanel
                              projects={projects}
                              chosen={project}
                              onProject={pickProject}
                              orchestras={orchestras}
                            />
                            <ClientContext value={conductorClient}>
                              <BoardCanvas
                                moved={prefs.moved}
                                onMoved={keepMoved}
                                zoomSlot={zoomSlot}
                                orchestras={orchestras}
                                groups={ordered}
                                project={project}
                                state={drawn}
                                nodes={treeNodes}
                                cloud={fleetAvailable}
                                targetPath={focusFolder(state)}
                                addressed={spokenTo && conductorFaceId(spokenTo.id)}
                                camera={prefs.camera}
                                beside={
                                  deskBeside
                                    ? DESK_SPACE
                                    : planned && planned.plan!.planId !== shut
                                      ? PLAN_SPACE
                                      : tasksBeside
                                        ? TASKS_SPACE
                                        : undefined
                                }
                                finding={finding}
                                found={found}
                                onFind={find}
                                asked={mayAct ? asked : undefined}
                                answering={
                                  deskBeside && deskShown !== undefined
                                    ? { id: deskShown, round: deskRound }
                                    : undefined
                                }
                                onAnswer={openDesk}
                                onCamera={keepCamera}
                                onFace={openFace}
                                onWork={openWork}
                                onGroup={aimAt}
                                onFold={fold}
                                onAllWork={() => setPrefs((old) => ({ ...old, view: 'kanban' }))}
                                unfolded={unfolded}
                                onMenu={shell.openMenu}
                                onChild={actOnChild}
                                onHalt={(id) => void halt(id)}
                                readOnly={conductorClient.getState().readOnly}
                              />
                            </ClientContext>
                          </div>
                          {deskBeside && deskPage}
                          {tasksBeside && (
                            <TaskPanel
                              orchestras={orchestras}
                              onFind={find}
                              onForget={mayAct ? forget : undefined}
                              onDrop={mayAct ? drop : undefined}
                              onClose={() => setPrefs((old) => ({ ...old, tasks: false }))}
                            />
                          )}
                          {spokenTo !== undefined && <CanvasTools groups={tools} />}
                          {available && !conductorClient.getState().readOnly && (
                            <>
                              {planned &&
                                (planned.plan!.planId === shut ? (
                                  <button
                                    type="button"
                                    className="cv-plan-open"
                                    onClick={() => setShut('')}
                                  >
                                    Kế hoạch của {planned.name}
                                  </button>
                                ) : (
                                  <PlanPanel
                                    key={planned.plan!.planId}
                                    client={conductorClient}
                                    orchestra={planned}
                                    onClose={() => setShut(planned.plan!.planId)}
                                    onReasons={setWhy}
                                  />
                                ))}
                            </>
                          )}
                          {/* A conductor's panel has its own box: one box at a time. */}
                          {(conductor === null || conductor === 'all') && (
                            <div className="cv-dock" data-conductor={spokenTo !== undefined}>
                              {fullBox && !chosenSession && (
                                <button
                                  type="button"
                                  className="cv-back"
                                  onClick={() => setFullBox(false)}
                                >
                                  Nhắn nhạc trưởng
                                </button>
                              )}
                              {spokenTo === undefined ? (
                                <ShellComposer client={client} shell={shell} />
                              ) : (
                                <ConductorDock
                                  key={spokenTo.id}
                                  id={spokenTo.id}
                                  name={spokenTo.name}
                                  head={spokenTo.role === 'lead'}
                                  send={(text) =>
                                    conductorClient.send({ type: 'send', id: spokenTo.id, text })
                                  }
                                  onOpen={() => openConductor({ id: spokenTo.id })}
                                  onOther={() => setFullBox(true)}
                                />
                              )}
                            </div>
                          )}
                        </RouteProvider>
                      </>
                    ) : (
                      <>
                        <ShellBoard
                          client={client}
                          shell={shell}
                          extra={jobCards}
                          orchestra={available ? conductorClient : undefined}
                        />
                        {/* The tree has the page; a chosen session brings the box back. */}
                        <div
                          className="cv-dock cv-dock--below"
                          hidden={shell.ledgerShown && !chosenSession}
                        >
                          <ShellComposer client={client} shell={shell} />
                        </div>
                      </>
                    )}
                  </div>
                  {conductor === null ? (
                    <ShellDrawer client={client} shell={shell} />
                  ) : (
                    <ConductorPane
                      client={conductorClient}
                      orchestras={orchestras}
                      target={conductor}
                      folder={focusFolder(state)}
                      onOpen={openConductor}
                      onClose={closePanel}
                    />
                  )}
                </div>
              </TerminalPreviewProvider>
            </>
          ) : (
            <ShellPageView client={client} shell={shell} />
          )}
        </div>
        <ShellDialogs
          client={client}
          shell={{
            ...shell,
            runPaletteItem: (item) => {
              if (onDesk && leavesDesk(item.target)) setView('canvas');
              shell.runPaletteItem(item);
            },
          }}
        />
        {dialog === 'new' && (
          <NewSession
            client={conductorClient}
            orchestras={orchestras}
            folders={sessionFolders(treeNodes, orchestras)}
            folder={focusFolder(state)}
            onCreated={(id) => {
              setDialog(null);
              openConductor({ id });
            }}
            onClose={() => setDialog(null)}
          />
        )}
        {dialog === 'trace' && (
          <ClientContext value={conductorClient}>
            <TraceView
              id={tracedOne?.id}
              name={tracedOne?.name}
              people={
                tracedOne
                  ? orchestras.filter((one) => one === tracedOne || one.parent === tracedOne.id)
                  : orchestras
              }
              onClose={() => setDialog(null)}
            />
          </ClientContext>
        )}
        {dialog === 'moveIn' && (
          <MoveIn
            client={conductorClient}
            projects={projectFolders(orchestras)}
            onClose={() => setDialog(null)}
          />
        )}
        {dialog === 'tidy' && (
          <Tidy
            client={conductorClient}
            running={
              orchestras.flatMap((one) => one.jobs).filter((job) => job.state === 'run').length
            }
            onClose={() => setDialog(null)}
          />
        )}
        {dialog === 'settings' && (
          <Settings
            client={conductorClient}
            folder={focusFolder(state) ?? projectFolders(orchestras)[0] ?? null}
            notify={prefs.notify}
            onNotify={(notify) => setPrefs((old) => ({ ...old, notify }))}
            onClose={() => setDialog(null)}
          />
        )}
      </div>
    </FaceIdsContext>
  );
}
