import { Icon } from '../components/Icon.js';
import type { BoardShellModel } from '../components/useBoardShell.js';
import type { IconName } from '../iconNames.js';

/** One picture per page: the rail shows no words, so no two may look alike. */
const PAGE_ICONS: Readonly<Partial<Record<string, IconName>>> = {
  changes: 'diff',
  openspec: 'layers',
  sessions: 'users',
  cloud: 'cloud',
  skills: 'book',
  mcp: 'plug',
  accounts: 'key',
};

export type CanvasView = 'canvas' | 'kanban' | 'text';

interface Props {
  shell: BoardShellModel;
  view: CanvasView;
  onView: (view: CanvasView) => void;
  /** Null where the server has no conductors. */
  conductors: {
    open: boolean;
    onToggle: () => void;
    onSettings: () => void;
    onTidy: () => void;
  } | null;
}

/** The narrow rail: both views, every page, and the tools that open beside or over them. */
export function CanvasRail({ shell, view, onView, conductors }: Props) {
  const { activePage, selectPage, navItems, redGuardCount, opened, sidebarCollapsed } = shell;
  const onBoard = activePage === 'board';
  const show = (next: CanvasView) => {
    onView(next);
    if (!onBoard) selectPage('board');
  };
  const views = [
    { id: 'canvas', label: 'Canvas', icon: 'canvas' },
    { id: 'kanban', label: 'Bảng việc', icon: 'columns' },
    // Only where there are conductors: the page shows their children.
    ...(conductors === null
      ? []
      : [{ id: 'text', label: 'Chữ của mọi con', icon: 'terminal' } as const]),
  ] as const;
  const tools = [
    {
      label: 'Danh sách phiên',
      icon: 'list',
      pressed: onBoard && !sidebarCollapsed,
      run: () => {
        if (!onBoard) selectPage('board');
        if (onBoard || sidebarCollapsed) shell.toggleSidebar();
      },
    },
    {
      label: 'Tệp',
      icon: 'folder',
      pressed: opened?.kind === 'files',
      run: () => {
        if (!onBoard && activePage !== 'ledger') selectPage('board');
        shell.toggleFiles();
      },
    },
    { label: 'Vai trò & model', icon: 'settings', run: () => shell.setRolesOpen(true) },
    ...(conductors === null
      ? []
      : [
          { label: 'Dọn phiên cũ', icon: 'trash', run: conductors.onTidy } as const,
          { label: 'Cài đặt nhạc trưởng', icon: 'sliders', run: conductors.onSettings } as const,
        ]),
    { label: 'Phím tắt', icon: 'keyboard', run: () => shell.setShortcutsOpen(true) },
  ] as const;
  return (
    <nav className="cv-rail" aria-label="Trang">
      {views.map(({ id, label, icon }) => (
        <button
          key={id}
          type="button"
          title={label}
          aria-label={label}
          aria-current={onBoard && view === id ? 'page' : undefined}
          onClick={() => show(id)}
        >
          <Icon name={icon} />
        </button>
      ))}
      {conductors !== null && (
        <button
          type="button"
          title="Nhạc trưởng"
          aria-label="Nhạc trưởng"
          aria-pressed={onBoard && conductors.open}
          onClick={() => {
            if (!onBoard) selectPage('board');
            if (onBoard || !conductors.open) conductors.onToggle();
          }}
        >
          <Icon name="music" />
        </button>
      )}
      <hr />
      {navItems
        .filter((item) => item.page !== 'board')
        .map((item) => (
          <button
            key={item.page}
            type="button"
            title={item.label}
            aria-label={
              item.page === 'guard' && redGuardCount > 0
                ? `${item.label}, ${redGuardCount} rủi ro đỏ`
                : item.label
            }
            aria-current={activePage === item.page ? 'page' : undefined}
            onClick={() => selectPage(item.page)}
          >
            <Icon name={PAGE_ICONS[item.page] ?? item.icon} />
            {item.page === 'guard' && redGuardCount > 0 && (
              <span className="cv-badge" aria-hidden="true">
                {redGuardCount}
              </span>
            )}
          </button>
        ))}
      <span className="cv-space" />
      {tools.map((tool) => (
        <button
          key={tool.label}
          type="button"
          title={tool.label}
          aria-label={tool.label}
          aria-pressed={'pressed' in tool ? tool.pressed : undefined}
          onClick={tool.run}
        >
          <Icon name={tool.icon} />
        </button>
      ))}
    </nav>
  );
}
