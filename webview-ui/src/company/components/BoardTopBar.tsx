/**
 * BoardTopBar: one row. On the left, the title and where the board is pointed (the
 * folder switcher); on the right, the new chat button, the company's health pill, the
 * search and the "⋯" menu. The menu holds the agent sidebar, the workspace files, the
 * git tree, the usage page and the shortcuts sheet, each labelled (with its shortcut, if any).
 * On a phone the title is kept for screen readers only and the new chat button shrinks to a plus.
 */

import { type ReactNode, useEffect, useId, useRef, useState } from 'react';

import type { CompanyClient } from '../companyClient.js';
import type { CompanyViewState } from '../companyState.js';
import type { IconName } from '../iconNames.js';
import type { LayoutMode } from '../layoutMode.js';
import { matchShortcut, type ShortcutId, shortcutKeysLabel, SHORTCUTS } from '../shortcuts.js';
import { ChatNewButton } from './ChatNewButton.js';
import { Icon } from './Icon.js';
import { StatusPill } from './StatusPill.js';
import { IconButton } from './ui.js';

export interface BoardTopBarProps {
  client: CompanyClient;
  state: CompanyViewState;
  mode: LayoutMode;
  sidebarCollapsed: boolean;
  onToggleSidebar: () => void;
  filesOpen: boolean;
  onToggleFiles: () => void;
  /** Whether the ledger can be opened: the server has accepted this connection's probe. */
  ledgerAvailable: boolean;
  ledgerOpen: boolean;
  onToggleLedger: () => void;
  /** Whether the platform is Apple; shortcut hints use its modifier symbols. */
  isMac: boolean;
  onOpenPalette: () => void;
  onOpenShortcuts: () => void;
  /** Opens the "Vai trò & model" dialog. */
  onOpenRoles: () => void;
  /** Opens the usage page: a route of its own, so the board is not drawn beneath it. */
  onOpenUsage: () => void;
  /** Drawn inside the shell's page header: only the board controls, with no row or heading of their own. */
  inHeader?: boolean;
  /** The page has its own "Phiên mới": the omp chat button moves into the menu. */
  chatInMenu?: boolean;
}

/** The key label of a registry shortcut, or null when the registry has none. */
function shortcutHint(id: ShortcutId, isMac: boolean): string | null {
  const def = SHORTCUTS.find((entry) => entry.id === id);
  return def === undefined ? null : shortcutKeysLabel(def, isMac);
}

/** A tooltip that carries the shortcut for an action, when the registry has one. */
function withShortcut(label: string, id: ShortcutId, isMac: boolean): string {
  const hint = shortcutHint(id, isMac);
  return hint === null ? label : `${label} (${hint})`;
}

interface ToolsMenuItem {
  key: string;
  icon: IconName;
  label: string;
  shortcut?: ShortcutId;
  /** Set for a tool that stays open or closed; the row reads as selected while it is open. */
  pressed?: boolean;
  onSelect: () => void;
}

/** The "⋯" menu: every tool that is not needed on every visit, each labelled and with its shortcut. */
function ToolsMenu({
  items,
  isMac,
  lead,
}: {
  items: readonly ToolsMenuItem[];
  isMac: boolean;
  lead?: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const menuId = useId();

  // The menu closes on a press outside it, or on Escape.
  useEffect(() => {
    if (!open) return undefined;
    const onPointerDown = (event: PointerEvent) => {
      if (event.target instanceof Node && rootRef.current?.contains(event.target)) return;
      setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (matchShortcut('board.escape', event)) setOpen(false);
    };
    document.addEventListener('pointerdown', onPointerDown);
    document.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('pointerdown', onPointerDown);
      document.removeEventListener('keydown', onKeyDown);
    };
  }, [open]);

  return (
    <div ref={rootRef} className="relative shrink-0">
      <IconButton
        icon="more"
        label="Công cụ khác"
        aria-expanded={open}
        aria-controls={menuId}
        onClick={() => setOpen((current) => !current)}
      />
      {open && (
        <div
          id={menuId}
          role="group"
          aria-label="Công cụ khác"
          className="ui-menu absolute top-full right-0 z-40 mt-1 w-60"
        >
          {lead}
          {items.map((item) => {
            const hint = item.shortcut === undefined ? null : shortcutHint(item.shortcut, isMac);
            return (
              <button
                key={item.key}
                type="button"
                aria-pressed={item.pressed}
                onClick={() => {
                  setOpen(false);
                  item.onSelect();
                }}
                className="ui-menu-item"
              >
                <Icon name={item.icon} className="text-text-muted" />
                <span className="min-w-0 flex-1 truncate">{item.label}</span>
                {hint !== null && <kbd className="ui-key">{hint}</kbd>}
                {item.pressed === true && <Icon name="check" className="text-accent-bright" />}
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

export function BoardTopBar({
  client,
  state,
  mode,
  sidebarCollapsed,
  onToggleSidebar,
  filesOpen,
  onToggleFiles,
  ledgerAvailable,
  ledgerOpen,
  onToggleLedger,
  isMac,
  onOpenPalette,
  onOpenShortcuts,
  onOpenRoles,
  onOpenUsage,
  inHeader = false,
  chatInMenu = false,
}: BoardTopBarProps) {
  const phone = mode === 'phone';
  const searchLabel = withShortcut('Tìm kiếm và lệnh', 'board.palette', isMac);
  const tools: ToolsMenuItem[] = [
    {
      key: 'agents',
      icon: 'users',
      label: 'Đàn agent',
      shortcut: 'board.sidebar',
      pressed: !sidebarCollapsed,
      onSelect: onToggleSidebar,
    },
    {
      key: 'roles',
      icon: 'settings',
      label: 'Vai trò & model',
      onSelect: onOpenRoles,
    },
    {
      key: 'files',
      icon: 'file-text',
      label: 'Tệp',
      shortcut: 'board.files',
      pressed: filesOpen,
      onSelect: onToggleFiles,
    },
    ...(ledgerAvailable
      ? [
          {
            key: 'ledger',
            icon: 'git-branch' as const,
            label: 'Cây git',
            shortcut: 'board.ledger' as const,
            pressed: ledgerOpen,
            onSelect: onToggleLedger,
          },
        ]
      : []),
    {
      key: 'usage',
      icon: 'bar-chart',
      label: 'Sử dụng token',
      onSelect: onOpenUsage,
    },
    {
      key: 'shortcuts',
      icon: 'keyboard',
      label: 'Phím tắt',
      shortcut: 'board.help',
      onSelect: onOpenShortcuts,
    },
  ];

  const controls = (
    <>
      {!chatInMenu && <ChatNewButton client={client} compact={phone} />}
      <StatusPill client={client} state={state} />
      <IconButton icon="search" label={searchLabel} onClick={onOpenPalette} />
      <ToolsMenu
        items={tools}
        isMac={isMac}
        {...(chatInMenu
          ? { lead: <ChatNewButton client={client} text="+ Phiên trò chuyện omp" /> }
          : {})}
      />
    </>
  );
  if (inHeader) return <div className="flex shrink-0 items-center gap-1">{controls}</div>;
  return (
    <header className="flex min-h-12 items-center gap-1 px-3">
      <h1 className={phone ? 'sr-only' : 'ui-title shrink-0'}>Agent Board</h1>
      <div className="min-w-0 flex-1" />
      {controls}
    </header>
  );
}
