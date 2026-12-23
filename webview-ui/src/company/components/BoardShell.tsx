/**
 * BoardShell: the whole Company surface, a full-screen board for runs on OMP.
 *
 * It owns the state the surfaces share: the subject the drawer shows, the artifact
 * a file view opened, the remembered shapes of the sidebar and the drawer, the
 * herdr tab, the folds of the project tree, and the one context menu. Every
 * action a row, card, drawer header or project header offers lives in that
 * menu; the surfaces keep only their content controls.
 */

import { type CSSProperties, useMemo } from 'react';

import type { CompanyClient } from '../companyClient.js';
import { COMPANY_PAGE_TRANSITION_MS } from '../constants.js';
import { faceIds, FaceIdsContext } from '../projects/faceIds.js';
import { BoardTopBar } from './BoardTopBar.js';
import { Icon } from './Icon.js';
import {
  ShellBoard,
  ShellComposer,
  ShellDialogs,
  ShellDrawer,
  ShellNotices,
  ShellPageView,
  ShellRail,
  ShellSidebar,
} from './ShellParts.js';
import { TerminalPreviewProvider } from './TerminalPreview.js';
import { IconButton } from './ui.js';
import { IS_MAC, useBoardShell } from './useBoardShell.js';

export interface BoardShellProps {
  client: CompanyClient;
}

export function BoardShell({ client }: BoardShellProps) {
  const shell = useBoardShell(client);
  const {
    state,
    activePage,
    mobileNavOpen,
    setMobileNavOpen,
    mobileViewport,
    ledgerShown,
    ledgerAvailable,
    redGuardCount,
    opened,
    setPaletteOpen,
    setShortcutsOpen,
    setRolesOpen,
    dismissSheet,
    mode,
    selectPage,
    toggleActiveLedgerPage,
    sidebarCollapsed,
    sidebar,
    subject,
    toggleSidebar,
    toggleFiles,
    boardAreaRef,
    navItems,
    treeNodes,
  } = shell;
  const faces = useMemo(() => faceIds(treeNodes), [treeNodes]);

  /** How many red risks wait, beside the title and on the guard's own item. */
  function redBadge(className = '') {
    return redGuardCount > 0 ? (
      <span
        aria-label={`${redGuardCount} rủi ro đỏ`}
        className={`ui-chip tabular-nums ${className}`}
        data-tone="bad"
      >
        {redGuardCount}
      </span>
    ) : null;
  }

  /** The phone menu: one page per row, under its group's heading. */
  function renderNavItems() {
    let previousGroup = '';
    return navItems.map((item) => {
      const showGroup = item.group !== previousGroup;
      previousGroup = item.group;
      return (
        <div key={item.page} className="flex flex-col">
          {showGroup && <p className="ui-meta px-2.5 pt-3 pb-1">{item.group}</p>}
          <button
            type="button"
            aria-current={activePage === item.page ? 'page' : undefined}
            onClick={() => selectPage(item.page)}
            className={`ui-menu-item min-h-11 ${activePage === item.page ? 'bg-raised font-semibold' : 'text-text-secondary'}`}
          >
            <Icon name={item.icon} className="shrink-0" />
            <span className="min-w-0 truncate">{item.label}</span>
            {item.page === 'guard' && redBadge('ml-auto')}
          </button>
        </div>
      );
    });
  }

  /** The board's controls: inside the page header on a desktop, in a row of their own on a phone. */
  function boardTopBar(inHeader: boolean) {
    return (
      <BoardTopBar
        state={state}
        client={client}
        sidebarCollapsed={sidebarCollapsed}
        mode={mode}
        onToggleSidebar={toggleSidebar}
        filesOpen={opened?.kind === 'files'}
        onToggleFiles={toggleFiles}
        ledgerAvailable={ledgerAvailable}
        ledgerOpen={ledgerShown}
        onToggleLedger={toggleActiveLedgerPage}
        isMac={IS_MAC}
        onOpenPalette={() => setPaletteOpen(true)}
        onOpenShortcuts={() => setShortcutsOpen(true)}
        onOpenRoles={() => setRolesOpen(true)}
        onOpenUsage={() => selectPage('usage')}
        inHeader={inHeader}
      />
    );
  }

  return (
    <FaceIdsContext value={faces}>
      <div
        className="company-ui company-shell-root flex h-full w-full flex-col overflow-hidden bg-bg"
        data-testid="company-workspace"
        style={{ '--company-page-transition': `${COMPANY_PAGE_TRANSITION_MS}ms` } as CSSProperties}
      >
        <header className="company-nav-mobile items-center gap-2 bg-panel px-2 py-1">
          <IconButton
            icon="menu"
            label={mobileNavOpen ? 'Đóng điều hướng' : 'Mở điều hướng'}
            aria-expanded={mobileNavOpen}
            onClick={() => setMobileNavOpen((open) => !open)}
          />
          <span className="shrink-0 font-semibold">Agent Board</span>
          {redBadge()}
          <span className="ui-meta min-w-0 flex-1 text-right">
            {navItems.find((item) => item.page === activePage)?.label ?? 'Bảng việc'}
          </span>
        </header>
        <header
          className="company-nav-desktop h-11 shrink-0 items-center gap-3 bg-panel px-3"
          aria-label="Điều hướng"
        >
          <span className="shrink-0 font-semibold tracking-tight">Agent Board</span>
          {redBadge()}
          <nav
            className="flex min-w-0 flex-1 items-center gap-0.5 overflow-x-auto"
            aria-label="Trang"
          >
            {navItems.map((item) => (
              <button
                key={item.page}
                type="button"
                aria-current={activePage === item.page ? 'page' : undefined}
                onClick={() => selectPage(item.page)}
                className={`flex min-h-8 shrink-0 cursor-pointer items-center gap-1.5 rounded-[9px] px-2.5 text-xs transition-colors duration-150 motion-reduce:transition-none ${activePage === item.page ? 'bg-raised font-semibold text-text' : 'text-text-secondary hover:bg-hover'}`}
              >
                <Icon name={item.icon} className="shrink-0" />
                <span className="whitespace-nowrap">{item.label}</span>
                {item.page === 'guard' && redBadge()}
              </button>
            ))}
          </nav>
          {(activePage === 'board' || activePage === 'ledger') && boardTopBar(true)}
        </header>
        {mobileViewport && mobileNavOpen && (
          <>
            <button
              type="button"
              aria-label="Đóng điều hướng"
              onClick={() => setMobileNavOpen(false)}
              className="fixed inset-0 z-40 cursor-default bg-black/55"
            />
            <nav
              className="fixed inset-x-0 top-12 z-50 max-h-[calc(100dvh-3rem)] overflow-y-auto rounded-b-[18px] bg-panel px-2 pt-1 pb-3 shadow-lg"
              aria-label="Trang"
            >
              {renderNavItems()}
            </nav>
          </>
        )}
        <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
          {activePage === 'board' || activePage === 'ledger' ? (
            <>
              <div key={activePage} className="company-shell-page flex min-h-0 flex-1 flex-col">
                {mobileViewport && boardTopBar(false)}
                <ShellNotices client={client} shell={shell} />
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
                        aria-label={sidebar === 'sheet' ? 'Đóng đàn agent' : 'Thu gọn đàn agent'}
                        onClick={sidebar === 'sheet' ? dismissSheet : toggleSidebar}
                        className={`${sidebar === 'sheet' ? 'fixed z-30' : 'absolute z-20'} inset-0 cursor-default bg-black/55`}
                      />
                    )}
                    {sidebar === 'rail' && <ShellRail shell={shell} />}
                    {(sidebar === 'docked' || sidebar === 'overlay' || sidebar === 'sheet') && (
                      <ShellSidebar client={client} shell={shell} presentation={sidebar} />
                    )}
                    {/* The composer sits under the board column only, so the agent list and the drawer run the full height. */}
                    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
                      <ShellBoard client={client} shell={shell} />
                      <ShellComposer client={client} shell={shell} />
                    </div>
                    <ShellDrawer client={client} shell={shell} />
                  </div>
                </TerminalPreviewProvider>
              </div>
            </>
          ) : (
            <ShellPageView client={client} shell={shell} />
          )}
          <ShellDialogs client={client} shell={shell} />
        </div>
      </div>
    </FaceIdsContext>
  );
}
