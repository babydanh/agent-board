import { Icon } from '../components/Icon.js';
import type { BoardShellModel } from '../components/useBoardShell.js';
import type { IconName } from '../iconNames.js';
import type { CanvasPrefs } from './canvasPrefs.js';

/** One picture per page: the rail shows no words, so no two may look alike. */
const PAGE_ICONS: Readonly<Partial<Record<string, IconName>>> = {
  changes: 'diff',
  ledger: 'sprout',
  openspec: 'layers',
  sessions: 'users',
  cloud: 'cloud',
  skills: 'book',
  mcp: 'plug',
  accounts: 'key',
};

export type CanvasView = CanvasPrefs['view'];

interface Props {
  shell: BoardShellModel;
  view: CanvasView;
  onView: (view: CanvasView) => void;
  /** Null where the server has no conductors. */
  conductors: {
    open: boolean;
    /** What waits at the desk. Null on a shared link: it has neither desk nor trace. */
    desk: number | null;
    /** The desk stands on the canvas. */
    deskOpen?: boolean;
    onTrace: () => void;
    onToggle: () => void;
    onSettings: () => void;
  } | null;
}

const MENU_ID = 'cv-rail-menu';

interface Entry {
  label: string;
  icon: IconName;
  run: () => void;
  /** The page shown now. */
  current?: boolean;
  pressed?: boolean;
  count?: number;
  /** Waits for the user: said on the picture itself. */
  waits?: number;
}

/**
 * The narrow rail: the mock-up's icons on it, every other page and tool behind one button that
 * names them.
 */
export function CanvasRail({ shell, view, onView, conductors }: Props) {
  const { activePage, selectPage, navItems, redGuardCount, opened, sidebarCollapsed } = shell;
  const onBoard = activePage === 'board';
  // The whole-page desk covers the panes: what is open there is out of sight.
  const inSight = onBoard && view !== 'desk';
  const toPanes = () => {
    if (view === 'desk') onView('canvas');
    if (!onBoard) selectPage('board');
  };
  const show = (next: CanvasView) => {
    onView(next);
    if (!onBoard) selectPage('board');
  };
  const boardView = (id: CanvasView, label: string, icon: IconName): Entry => ({
    label,
    icon,
    current: onBoard && view === id,
    run: () => show(id),
  });
  const page = (item: (typeof navItems)[number]): Entry => ({
    label: item.label,
    icon: PAGE_ICONS[item.page] ?? item.icon,
    current: activePage === item.page,
    ...(item.page === 'guard' && redGuardCount > 0 ? { count: redGuardCount } : {}),
    run: () => selectPage(item.page),
  });
  // Without conductors the factory has nothing to show: the terminals stand in its place.
  const sessions = boardView('canvas', 'Phiên', 'canvas');
  const rail: Entry[] = [
    ...(conductors === null
      ? [{ ...sessions, current: onBoard && (view === 'canvas' || view === 'factory') }]
      : [boardView('factory', 'Xưởng', 'house'), sessions]),
    // Only where there are conductors: the page shows their children.
    ...(conductors === null ? [] : [boardView('text', 'Chữ của mọi con', 'terminal')]),
    ...navItems.filter((item) => item.page === 'ledger').map(page),
  ];
  if (conductors !== null && conductors.desk !== null) {
    const { desk, deskOpen, onTrace } = conductors;
    rail.push(
      { ...boardView('desk', 'Bàn trả lời', 'help'), waits: desk, pressed: deskOpen },
      { label: 'Vết', icon: 'file-text', run: onTrace },
    );
  }
  const more: Entry[] = [
    boardView('kanban', 'Bảng việc', 'columns'),
    ...(conductors === null
      ? []
      : [
          {
            label: 'Nhạc trưởng',
            icon: 'music',
            pressed: inSight && conductors.open,
            run: () => {
              toPanes();
              if (inSight || !conductors.open) conductors.onToggle();
            },
          } as const,
        ]),
    ...navItems.filter((item) => item.page !== 'board' && item.page !== 'ledger').map(page),
    {
      label: 'Danh sách phiên',
      icon: 'list',
      pressed: inSight && !sidebarCollapsed,
      run: () => {
        toPanes();
        if (inSight || sidebarCollapsed) shell.toggleSidebar();
      },
    },
    {
      label: 'Tệp',
      icon: 'folder',
      pressed: opened?.kind === 'files' && (inSight || !onBoard),
      run: () => {
        if (activePage !== 'ledger') toPanes();
        // Another page let go of it: there it always opens.
        if (inSight || !onBoard || opened?.kind !== 'files') shell.toggleFiles();
      },
    },
    { label: 'Vai trò & model', icon: 'settings', run: () => shell.setRolesOpen(true) },
    { label: 'Phím tắt', icon: 'keyboard', run: () => shell.setShortcutsOpen(true) },
  ];
  const button = (entry: Entry, named: boolean) => (
    <button
      key={entry.label}
      type="button"
      title={named ? undefined : entry.label}
      aria-label={
        named ? undefined : entry.waits ? `${entry.label}, ${entry.waits} chờ bạn` : entry.label
      }
      aria-current={entry.current ? 'page' : undefined}
      aria-pressed={entry.pressed}
      // Picking from the menu closes it.
      {...(named ? { popoverTarget: MENU_ID, popoverTargetAction: 'hide' as const } : {})}
      onClick={entry.run}
    >
      <Icon name={entry.icon} />
      {named && <span>{entry.label}</span>}
      {!!entry.waits && (
        <span className="cv-badge" aria-hidden="true">
          {entry.waits}
        </span>
      )}
      {named && entry.count !== undefined && <em>{entry.count}</em>}
    </button>
  );
  const risks = redGuardCount > 0 ? `Thêm, ${redGuardCount} rủi ro đỏ` : 'Thêm';
  return (
    <nav className="cv-rail" aria-label="Trang">
      {rail.map((entry) => button(entry, false))}
      <span className="cv-space" />
      <button
        type="button"
        title="Thêm"
        aria-label={risks}
        aria-current={more.some((entry) => entry.current) ? 'page' : undefined}
        popoverTarget={MENU_ID}
      >
        <Icon name="more" />
        {redGuardCount > 0 && (
          <span className="cv-badge" aria-hidden="true">
            {redGuardCount}
          </span>
        )}
      </button>
      {conductors !== null && (
        <button
          type="button"
          title="Cài đặt nhạc trưởng"
          aria-label="Cài đặt nhạc trưởng"
          onClick={conductors.onSettings}
        >
          <Icon name="sliders" />
        </button>
      )}
      <div id={MENU_ID} className="cv-rail-menu" popover="auto">
        {more.map((entry) => button(entry, true))}
      </div>
    </nav>
  );
}
