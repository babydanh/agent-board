/**
 * BoardShell: the whole Company surface, a full-screen board for runs on OMP.
 *
 * It owns the state the surfaces share: the subject the drawer shows, the artifact
 * a file view opened, the remembered shapes of the sidebar and the drawer, the
 * herdr tab, the folds of the project tree, and the one context menu. Every
 * action a row, card, drawer header or project header offers lives in that
 * menu; the surfaces keep only their content controls.
 */

import type { CSSProperties } from 'react';

import type { CompanyClient } from '../companyClient.js';
import { COMPANY_PAGE_TRANSITION_MS } from '../constants.js';
import { AgentRail } from './AgentRail.js';
import { BoardTopBar } from './BoardTopBar.js';
import { Icon } from './Icon.js';
import {
  ShellBoard,
  ShellComposer,
  ShellDialogs,
  ShellDrawer,
  ShellNotices,
  ShellPageView,
  ShellSidebar,
} from './ShellParts.js';
import { TerminalPreviewProvider } from './TerminalPreview.js';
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
    openMenu,
    mode,
    selectPage,
    toggleActiveLedgerPage,
    sidebarCollapsed,
    sidebar,
    collapsedProjects,
    subject,
    selectedSessionId,
    selectedPaneId,
    toggleSidebar,
    toggleProject,
    selectSession,
    openHerdr,
    openSleeping,
    selectWorkspaceSession,
    toggleFiles,
    boardAreaRef,
    navItems,
  } = shell;

  /** The phone menu: one page per row, under its group's heading. */
  function renderNavItems() {
    let previousGroup = '';
    return navItems.map((item) => {
      const showGroup = item.group !== previousGroup;
      previousGroup = item.group;
      return (
        <div key={item.page} className="flex flex-col">
          {showGroup && (
            <p className="px-3 pb-1 pt-4 text-2xs font-medium uppercase tracking-wider text-text-muted">
              {item.group}
            </p>
          )}
          <button
            type="button"
            aria-current={activePage === item.page ? 'page' : undefined}
            onClick={() => selectPage(item.page)}
            className={`flex min-h-10 items-center gap-3 rounded-(--company-radius-sm) px-3 text-left text-sm transition-colors duration-150 hover:bg-hover motion-reduce:transition-none ${activePage === item.page ? 'bg-selected text-text' : 'text-text-secondary'}`}
          >
            <Icon name={item.icon} className="shrink-0" />
            <span className="truncate">{item.label}</span>
            {item.page === 'guard' && redGuardCount > 0 && (
              <span
                aria-label={`${redGuardCount} rủi ro đỏ`}
                className="ml-auto min-w-5 rounded-full bg-danger/12 px-1.5 text-center text-2xs text-danger"
              >
                {redGuardCount}
              </span>
            )}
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
    <div
      className="company-ui company-shell-root flex h-full w-full flex-col overflow-hidden bg-bg"
      data-testid="company-workspace"
      style={{ '--company-page-transition': `${COMPANY_PAGE_TRANSITION_MS}ms` } as CSSProperties}
    >
      <header className="company-nav-mobile items-center gap-3 border-b border-hairline bg-panel px-3 py-2">
        <button
          type="button"
          aria-label={mobileNavOpen ? 'Đóng điều hướng' : 'Mở điều hướng'}
          aria-expanded={mobileNavOpen}
          onClick={() => setMobileNavOpen((open) => !open)}
          className="company-icon-btn touch-target shrink-0"
        >
          <Icon name="menu" />
        </button>
        <span className="font-medium">Agent Board</span>
        {redGuardCount > 0 && (
          <span
            aria-label={`${redGuardCount} rủi ro đỏ`}
            className="rounded-full bg-danger/12 px-1.5 text-2xs text-danger"
          >
            {redGuardCount}
          </span>
        )}
        <span className="min-w-0 flex-1 truncate text-right text-sm text-text-secondary">
          {navItems.find((item) => item.page === activePage)?.label ?? 'Bảng việc'}
        </span>
      </header>
      <header
        className="company-nav-desktop h-10 shrink-0 items-center gap-3 border-b border-hairline bg-panel px-3"
        aria-label="Điều hướng"
      >
        <span className="shrink-0 font-semibold tracking-tight">Agent Board</span>
        {redGuardCount > 0 && (
          <span
            aria-label={`${redGuardCount} rủi ro đỏ`}
            className="rounded-full bg-danger/12 px-1.5 text-2xs text-danger"
          >
            {redGuardCount}
          </span>
        )}
        <nav className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto" aria-label="Trang">
          {navItems.map((item) => (
            <button
              key={item.page}
              type="button"
              aria-current={activePage === item.page ? 'page' : undefined}
              onClick={() => selectPage(item.page)}
              className={`flex min-h-8 shrink-0 items-center gap-1.5 rounded-(--company-radius-sm) px-2.5 text-xs transition-colors duration-150 hover:bg-hover motion-reduce:transition-none ${activePage === item.page ? 'bg-selected text-text' : 'text-text-secondary'}`}
            >
              <Icon name={item.icon} className="shrink-0" />
              <span className="whitespace-nowrap">{item.label}</span>
              {item.page === 'guard' && redGuardCount > 0 && (
                <span
                  aria-label={`${redGuardCount} rủi ro đỏ`}
                  className="rounded-full bg-danger/12 px-1.5 text-2xs text-danger"
                >
                  {redGuardCount}
                </span>
              )}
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
            className="fixed inset-0 z-40 cursor-default bg-black/40"
          />
          <nav
            className="fixed inset-x-0 top-12 z-50 max-h-[calc(100dvh-3rem)] overflow-y-auto border-b border-hairline bg-panel p-3 shadow-lg"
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
                      className={`${sidebar === 'sheet' ? 'fixed z-30' : 'absolute z-20'} inset-0 cursor-default bg-black/40`}
                    />
                  )}
                  {sidebar === 'rail' && (
                    <AgentRail
                      state={state}
                      selectedSessionId={selectedSessionId}
                      selectedPaneId={selectedPaneId}
                      collapsedProjects={collapsedProjects}
                      onExpand={toggleSidebar}
                      onSelectSession={selectSession}
                      onSelectWorkspaceSession={selectWorkspaceSession}
                      onOpenHerdr={openHerdr}
                      onOpenSleeping={openSleeping}
                      onToggleProject={toggleProject}
                      onMenu={openMenu}
                    />
                  )}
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
  );
}
