/** The parts of the Board's shell both of its layouts show. Each draws what useBoardShell holds. */

import type { OrchestraClient } from '../../orchestra/client.js';
import { boardFlow, planningPrompts } from '../boardView.js';
import type { CompanyClient } from '../companyClient.js';
import type { CompanyViewState } from '../companyState.js';
import { cloudFolderKey, writeCloudFolders } from '../fleet/cloudFolders.js';
import { cloudNodeId, parseCloudNodeId, pausedMachineNotice } from '../fleet/cloudNodes.js';
import { randomSuffix, slugFromPrompt } from '../fleet/cloudTaskPick.js';
import { FLEET_ACTION_LABEL } from '../fleet/fleetActionLabel.js';
import { fleetStore } from '../fleet/fleetClient.js';
import { FleetView } from '../fleet/FleetView.js';
import { GuardView } from '../fleet/GuardView.js';
import { folderIdentityOf, foldersWaitingForSnapshot, showsAllFolders } from '../folderIdentity.js';
import { ledgerStore } from '../ledger/ledgerClient.js';
import { LedgerView } from '../ledger/LedgerView.js';
import { AccountsPage } from '../library/AccountsPage.js';
import { McpPage } from '../library/McpPage.js';
import { SkillsPage } from '../library/SkillsPage.js';
import { StoragePage } from '../library/StoragePage.js';
import { ChangesPage } from '../projects/ChangesPage.js';
import { contextOfNode } from '../projects/contextChip.js';
import { LayeredSettingsDialog } from '../projects/LayeredSettingsDialog.js';
import { NewSessionDialog } from '../projects/NewSessionDialog.js';
import { projectStore } from '../projects/projectClient.js';
import { sessionChanges } from '../projects/projectNodeTargets.js';
import { StoppedHistoryDialog } from '../projects/StoppedHistoryDialog.js';
import { StoppedSessionDialog } from '../projects/StoppedSessionDialog.js';
import { pendingContract } from '../selection.js';
import { ShareDialog } from '../share/ShareDialog.js';
import { clampSidebarWidth } from '../sidebarPrefs.js';
import { AgentContextMenu } from './AgentContextMenu.js';
import { AgentRail } from './AgentRail.js';
import { AgentSessionsPage } from './AgentSessionsPage.js';
import { AgentSidebar, type AgentSidebarProps } from './AgentSidebar.js';
import { AttentionBar } from './AttentionBar.js';
import { BusyNote } from './BusyNote.js';
import { CommandPalette } from './CommandPalette.js';
import { CompanyBoard, type LaneExtra } from './CompanyBoard.js';
import { CompanyButton } from './CompanyButton.js';
import { DetailDrawer } from './DetailDrawer.js';
import { OpenSpecPage } from './OpenSpecPage.js';
import { PromptComposer } from './PromptComposer.js';
import { RolesDialog } from './RolesDialog.js';
import { ShortcutsSheet } from './ShortcutsSheet.js';
import { IconButton } from './ui.js';
import { UsagePage } from './usage/UsagePage.js';
import { type BoardShellModel, IS_MAC } from './useBoardShell.js';
import { WorkDialogHost } from './WorkDialogHost.js';

interface ShellPartProps {
  client: CompanyClient;
  shell: BoardShellModel;
}

/**
 * The words of the snapshot banner. In all mode it names the folders still waiting for a fresh
 * snapshot, so the reader knows which folder's board may be behind.
 */
function snapshotNoticeText(state: CompanyViewState): string {
  const waiting = showsAllFolders(state) ? foldersWaitingForSnapshot(state) : [];
  if (waiting.length === 0) {
    return 'Có thay đổi đã bị bỏ sót; đang chờ một bản chụp mới từ máy chủ.';
  }
  return `Có thay đổi đã bị bỏ sót ở ${waiting.join(', ')}; đang chờ một bản chụp mới từ máy chủ.`;
}

/** What the board says on top of itself: stale snapshot, a running command, why a click opened nothing, what waits on you. */
/** `asks: false` leaves out what waits on the user, where the page already shows it. */
export function ShellNotices({ shell, asks = true }: ShellPartProps & { asks?: boolean }) {
  const {
    projectBusy,
    state,
    fleet,
    setOpened,
    sessionNotice,
    setSessionNotice,
    pausedMachine,
    pushableClean,
    setPushableClean,
    pendingQuestions,
    openContract,
  } = shell;
  return (
    <>
      {state.needsSnapshot && (
        <div className="px-3 py-0.5">
          <p className="ui-note" data-tone="warn">
            {snapshotNoticeText(state)}
          </p>
        </div>
      )}
      {state.workspaceSelectionNotice !== null && (
        <div className="px-3 py-0.5">
          <p
            role="status"
            data-testid="workspace-selection-notice"
            className="ui-note"
            data-tone="warn"
          >
            {state.workspaceSelectionNotice}
          </p>
        </div>
      )}
      {fleet.action !== null && fleet.action.kind !== 'terminal' && (
        <div data-testid="fleet-busy" className="px-3 py-0.5">
          <BusyNote
            text={`${FLEET_ACTION_LABEL[fleet.action.kind]} trên ${fleet.action.machine} (${fleet.action.session})…`}
            since={fleet.action.startedAt}
            onCancel={fleetStore.cancelAction}
          />
        </div>
      )}
      {projectBusy !== null && (
        <div data-testid="project-busy" className="px-3 py-0.5">
          <BusyNote text={projectBusy} />
        </div>
      )}
      {sessionNotice !== null && (
        <div className="px-3 py-0.5">
          <p role="status" data-testid="session-open-notice" className="ui-note" data-tone="warn">
            <span className="min-w-0 flex-1">{sessionNotice}</span>
            {pausedMachine !== null && sessionNotice === pausedMachineNotice(pausedMachine) && (
              <CompanyButton
                size="sm"
                variant="accent"
                disabled={fleet.action !== null}
                onClick={() => fleetStore.wakeMachine(pausedMachine)}
              >
                {fleet.action?.kind === 'wake' ? 'Đang bật máy…' : `Bật máy ${pausedMachine}`}
              </CompanyButton>
            )}
            {pushableClean !== null &&
              sessionNotice?.startsWith('Không xoá được phiên cloud') === true && (
                <CompanyButton
                  size="sm"
                  variant="accent"
                  disabled={fleet.action !== null}
                  title="Đẩy nhánh cloud/… của phiên lên GitHub (không phải main), rồi xóa phiên trên máy. Commit không mất."
                  onClick={() => {
                    fleetStore.cleanTask(pushableClean.machine, pushableClean.session, true);
                    setPushableClean(null);
                    setSessionNotice(null);
                  }}
                >
                  Đẩy nhánh rồi xóa
                </CompanyButton>
              )}
            <IconButton
              icon="close"
              label="Đóng thông báo"
              onClick={() => setSessionNotice(null)}
            />
          </p>
        </div>
      )}
      <AttentionBar
        contract={pendingContract(state)}
        questions={asks ? pendingQuestions : []}
        identityOf={(id) => folderIdentityOf(state, id)}
        onOpenContract={() => openContract(null)}
        onOpenQuestion={(questionId) => setOpened({ kind: 'question', questionId })}
      />
    </>
  );
}

/** The Project tree beside the board. */
/** The sessions as a narrow row of faces, where the list is folded away. */
export function ShellRail({ shell }: Pick<ShellPartProps, 'shell'>) {
  return (
    <AgentRail
      state={shell.state}
      selectedSessionId={shell.selectedSessionId}
      selectedPaneId={shell.selectedPaneId}
      collapsedProjects={shell.collapsedProjects}
      onExpand={shell.toggleSidebar}
      onSelectSession={shell.selectSession}
      onSelectWorkspaceSession={shell.selectWorkspaceSession}
      onOpenHerdr={shell.openHerdr}
      onOpenSleeping={shell.openSleeping}
      onToggleProject={shell.toggleProject}
      onMenu={shell.openMenu}
    />
  );
}

export function ShellSidebar({
  client,
  shell,
  presentation,
}: ShellPartProps & { presentation: AgentSidebarProps['presentation'] }) {
  const {
    cloudFolders,
    projects,
    selectedProjectId,
    setSelectedProjectId,
    setNewSessionNode,
    cloudRequest,
    setCloudFolders,
    setStoppedNode,
    setStoppedHistoryOpen,
    state,
    fleet,
    fleetAvailable,
    treeNodes,
    opened,
    prefs,
    setPrefs,
    setRolesOpen,
    openMenu,
    selectedSessionId,
    selectedPaneId,
    toggleSidebar,
    dismissSheet,
    openProjectChanges,
    openProjectSettings,
    openProjectSession,
    openCloudNode,
    createProjectFromPickedFolder,
  } = shell;
  return (
    <AgentSidebar
      width={prefs.width}
      presentation={presentation}
      onWidthChange={(width) =>
        setPrefs((current) => ({ ...current, width: clampSidebarWidth(width) }))
      }
      onCollapse={toggleSidebar}
      projectTree={{
        nodes: treeNodes,
        selectedProjectId,
        onSelectProject: (projectId) => {
          setSelectedProjectId(projectId);
          if (projectId === null) {
            client.setViewMode('all');
            return;
          }
          const node = projects.nodes.find((candidate) => candidate.id === projectId);
          if (node?.path !== undefined) {
            client.setFocusFolder(node.path);
            client.setViewMode('folder');
          }
        },
        onCreateProject: () => void createProjectFromPickedFolder(),
        onOpenChanges: openProjectChanges,
        onOpenSettings: openProjectSettings,
        onNewSession: (nodeId, engine) =>
          setNewSessionNode({
            nodeId,
            ...(engine === undefined ? {} : { engine }),
          }),
        onOpenSession: openProjectSession,
        onOpenStopped: (node) => {
          const cloud = parseCloudNodeId(node.id);
          if (cloud === null) setStoppedNode(node);
          else openCloudNode(node, cloud.machine, cloud.session);
        },
        onOpenStoppedHistory: () => setStoppedHistoryOpen(true),
        onMenu: openMenu,
        store: projectStore,
        selection: {
          sessionId:
            opened?.kind === 'cloud'
              ? cloudNodeId(opened.machine, opened.session)
              : selectedSessionId,
          paneId: selectedPaneId,
        },
        contextOf: (node) => contextOfNode(node, state.sessions),
        ...(fleetAvailable
          ? {
              cloud: {
                machines: fleet.snapshot?.machines ?? [],
                onCreate: ({ machine, prompt, engine, nodeId }) => {
                  const slug = slugFromPrompt(prompt, randomSuffix());
                  if (nodeId !== undefined) {
                    // The tmux session is named after the slug, so its row can be placed before the machine reports it.
                    const next = {
                      ...cloudFolders,
                      [cloudFolderKey(machine, slug)]: nodeId,
                    };
                    setCloudFolders(next);
                    writeCloudFolders(next);
                  }
                  fleetStore.createTask({
                    machine,
                    repo: 'all',
                    slug,
                    prompt,
                    engine,
                  });
                },
                nodes: projects.nodes,
                // The drawer's own panel reports a failed terminal, so the section keeps its error for creation.
                error: opened?.kind === 'cloud' ? null : fleet.actionError,
                busy: fleet.action !== null,
                request: cloudRequest,
              },
            }
          : {}),
      }}
      onOpenRoles={() => setRolesOpen(true)}
      onDismiss={dismissSheet}
    />
  );
}

/** The lanes, or Cây git in their place. */
export function ShellBoard({
  client,
  shell,
  extra,
  orchestra,
}: ShellPartProps & { extra?: LaneExtra; orchestra?: OrchestraClient }) {
  const {
    projects,
    paneCheckout,
    state,
    ledgerShown,
    treeNodes,
    opened,
    setOpened,
    openMenu,
    selectPage,
    lanes,
    squadFolder,
    ledgerBoardSessions,
    ledgerPanes,
    ledgerFocus,
    ledgerFolders,
    selectedSessionId,
    selectedPaneId,
    selectedWorkItem,
    selectedSquad,
    selectSession,
    selectTask,
    openProjectChanges,
    openCloudNode,
    openHerdr,
    openSleeping,
    openWorkItemCard,
  } = shell;
  return ledgerShown ? (
    <LedgerView
      orchestra={orchestra}
      boardSessions={ledgerBoardSessions}
      focus={ledgerFocus}
      folders={ledgerFolders}
      onOpenBoardSession={selectSession}
      panes={ledgerPanes}
      onOpenHerdr={openHerdr}
      onOpenSleeping={openSleeping}
      onClose={() => selectPage('board')}
      onCompare={(repo, branch) => {
        // The ledger writes `V:/a/b`, the Project tree may write `V:\a\b`: compare them separator- and case-blind.
        const key = (value: string) => value.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
        const repository = projects.nodes.find(
          (node) =>
            node.kind === 'repository' && node.path !== undefined && key(node.path) === key(repo),
        );
        const branchCheckout = projects.nodes.find(
          (node) =>
            node.kind === 'checkout' && node.parentId === repository?.id && node.branch === branch,
        );
        if (branchCheckout?.path) openProjectChanges(branchCheckout.path, 'compare', branch);
      }}
    />
  ) : (
    <CompanyBoard
      lanes={lanes}
      flow={boardFlow(
        lanes,
        squadFolder?.settings?.maxParallel ?? state.settings?.maxWorkers ?? null,
      )}
      squadFolder={squadFolder}
      planning={planningPrompts(state)}
      {...(extra === undefined ? {} : { extra })}
      onSelectSession={selectSession}
      onSelectTask={selectTask}
      onOpenHerdr={openHerdr}
      selectedPaneId={selectedPaneId}
      selectedSessionId={selectedSessionId}
      selectedWorkItem={selectedWorkItem}
      onOpenWorkItem={openWorkItemCard}
      selectedSquad={selectedSquad}
      onOpenSquad={(ref) => setOpened({ kind: 'squad', ...ref })}
      client={client}
      onMenu={openMenu}
      selectedCloudId={
        opened?.kind === 'cloud' ? cloudNodeId(opened.machine, opened.session) : null
      }
      onOpenCloud={(machine, session) => {
        const node = treeNodes.find((entry) => entry.id === cloudNodeId(machine, session));
        if (node !== undefined) openCloudNode(node, machine, session);
      }}
      changesFor={(card) => {
        const { subject } = card;
        if (subject.kind === 'cloud') return null;
        // The session in the pane knows where it edits; the pane's own repo is the fallback.
        const checkout =
          (subject.kind === 'herdr' ? paneCheckout.get(subject.paneId) : undefined) ??
          card.checkout;
        // The counts are the session's own: sessions sharing a checkout must not all show its total.
        const session = projects.nodes.find(
          (node) =>
            node.kind === 'session' &&
            (subject.kind === 'herdr'
              ? node.herdrPaneId === subject.paneId
              : node.boardSessionId === subject.sessionId),
        );
        const changes = sessionChanges(session);
        return checkout === null || changes === null ? null : { checkout, ...changes };
      }}
      onOpenChanges={(checkout) => openProjectChanges(checkout)}
      identityOf={(id) => folderIdentityOf(state, id)}
    />
  );
}

/** The one message box; a phone drawer with an input of its own takes its place. */
export function ShellComposer({ client, shell }: ShellPartProps) {
  const { cloudTarget, ledgerFolders, composerHidden } = shell;
  return composerHidden ? null : (
    <PromptComposer
      client={client}
      projectFolders={ledgerFolders}
      {...(cloudTarget === undefined ? {} : { cloudTarget })}
    />
  );
}

/** What is open, at the side. */
export function ShellDrawer({ client, shell }: ShellPartProps) {
  const {
    state,
    opened,
    setOpened,
    artifactId,
    setArtifactId,
    drawerPrefs,
    setDrawerPrefs,
    tabPrefs,
    setTabPrefs,
    herdrTab,
    setHerdrTab,
    openMenu,
    workItemAction,
    setWorkItemAction,
    sidebarFootprint,
    lanes,
    subject,
    openSessionTab,
    closeDrawer,
  } = shell;
  return (
    <DetailDrawer
      client={client}
      state={state}
      subject={subject}
      lanes={lanes}
      artifactId={artifactId}
      onOpen={setOpened}
      onOpenSessionTab={openSessionTab}
      onOpenArtifact={(id) => {
        setArtifactId(id);
        setOpened({ kind: 'files' });
      }}
      onClearArtifact={() => setArtifactId(null)}
      onClose={closeDrawer}
      herdrTab={herdrTab}
      onHerdrTab={setHerdrTab}
      sessionTab={tabPrefs.session}
      onSessionTab={(tab) => setTabPrefs({ session: tab })}
      prefs={drawerPrefs}
      onPrefsChange={setDrawerPrefs}
      sidebarWidth={sidebarFootprint}
      onMenu={openMenu}
      workItemAction={
        opened?.kind === 'workItem' &&
        workItemAction?.ref.id === opened.id &&
        workItemAction.ref.workspacePath === opened.workspacePath
          ? { action: workItemAction.action, token: workItemAction.token }
          : null
      }
      onWorkItemActionHandled={(token) =>
        setWorkItemAction((current) => (current?.token === token ? null : current))
      }
    />
  );
}

/** Every page that is not the board or Cây git. */
export function ShellPageView({ client, shell }: ShellPartProps) {
  const {
    cloudRequest,
    selectedCheckoutId,
    changesTab,
    compareBranchA,
    ledger,
    fleet,
    refreshFleet,
    activePage,
    ledgerAvailable,
    fleetAvailable,
    selectPage,
  } = shell;
  return activePage === 'cloud' ? (
    <FleetView request={cloudRequest} />
  ) : activePage === 'guard' ? (
    <GuardView />
  ) : activePage === 'sessions' ? (
    <AgentSessionsPage
      localSessions={ledger.view?.sessions ?? []}
      machines={fleet.snapshot?.machines ?? []}
      onRefreshFleet={refreshFleet}
      fleetAvailable={fleetAvailable}
      localAvailable={ledgerAvailable}
    />
  ) : activePage === 'openspec' ? (
    <OpenSpecPage
      changes={ledger.openSpecChanges}
      loading={ledger.latest.openSpec !== null}
      error={ledger.openSpecError}
      file={ledger.openSpecFile}
      onRefresh={() => ledgerStore.requestOpenSpec()}
      onOpenFile={(change, file) =>
        ledgerStore.requestOpenSpecFile(change.worktree, change.id, file)
      }
      onCloseFile={() => ledgerStore.clearOpenSpecFile()}
    />
  ) : activePage === 'changes' ? (
    <ChangesPage
      store={projectStore}
      checkoutId={selectedCheckoutId}
      initialTab={changesTab}
      initialBranchA={compareBranchA}
      onClose={() => selectPage('board')}
    />
  ) : activePage === 'usage' ? (
    <div key="usage-page" className="company-shell-page flex min-h-0 flex-1 flex-col">
      <UsagePage client={client} />
    </div>
  ) : activePage === 'storage' ? (
    <div key="storage-page" className="company-shell-page flex min-h-0 flex-1 flex-col">
      <StoragePage />
    </div>
  ) : activePage === 'skills' ? (
    <div key="skills-page" className="company-shell-page flex min-h-0 flex-1 flex-col">
      <SkillsPage />
    </div>
  ) : activePage === 'mcp' ? (
    <div key="mcp-page" className="company-shell-page flex min-h-0 flex-1 flex-col">
      <McpPage />
    </div>
  ) : (
    <div key="accounts-page" className="company-shell-page flex min-h-0 flex-1 flex-col">
      <AccountsPage />
    </div>
  );
}

/** Every dialog, the palette and the one context menu. */
export function ShellDialogs({ client, shell }: ShellPartProps) {
  const {
    projects,
    projectSettingsNode,
    setProjectSettingsNode,
    newSessionNode,
    setNewSessionNode,
    stoppedNode,
    setStoppedNode,
    stoppedHistoryOpen,
    setStoppedHistoryOpen,
    shareRequest,
    setShareRequest,
    state,
    paletteOpen,
    setPaletteOpen,
    shortcutsOpen,
    setShortcutsOpen,
    rolesOpen,
    setRolesOpen,
    menu,
    closeMenu,
    runWorkItemMenuAction,
    workDialog,
    setWorkDialog,
    paletteItems,
    toggleProject,
    selectSession,
    selectTask,
    runProjectNodeAction,
    globalOmpRoleModels,
    openHerdr,
    openSessionTab,
    selectWorkspaceSession,
    openContract,
    selectSquad,
    closeRemovedSquad,
    toggleDrawerMaximized,
    runPaletteItem,
  } = shell;
  return (
    <>
      {projectSettingsNode !== null && (
        <LayeredSettingsDialog
          store={projectStore}
          nodeId={projectSettingsNode}
          globalOmpRoleModels={globalOmpRoleModels}
          onClose={() => setProjectSettingsNode(null)}
        />
      )}
      {newSessionNode !== null && (
        <NewSessionDialog
          store={projectStore}
          nodeId={newSessionNode.nodeId}
          {...(newSessionNode.engine === undefined ? {} : { initialEngine: newSessionNode.engine })}
          onClose={() => setNewSessionNode(null)}
          onStarted={({ sessionId, engine, folderPath }) => {
            setNewSessionNode(null);
            // Claude and agy open as interactive agents in a herdr tab: show that pane's screen.
            if (engine !== 'omp') {
              openHerdr(sessionId, 'screen', true);
              return;
            }
            // An omp chat lives in its folder's board, so the board switches there to show it.
            if (folderPath !== undefined) selectWorkspaceSession(folderPath, sessionId);
          }}
        />
      )}
      {shareRequest !== null && (
        <ShareDialog request={shareRequest} onClose={() => setShareRequest(null)} />
      )}
      {stoppedHistoryOpen && (
        <StoppedHistoryDialog
          store={projectStore}
          onOpen={(node) => setStoppedNode(node)}
          onClose={() => setStoppedHistoryOpen(false)}
        />
      )}
      {stoppedNode !== null && (
        <StoppedSessionDialog
          // The tree refreshes while it is open: show the node's newest facts.
          node={projects.nodes.find((candidate) => candidate.id === stoppedNode.id) ?? stoppedNode}
          client={client}
          store={projectStore}
          onClose={() => setStoppedNode(null)}
          onWoken={(target) => {
            setStoppedNode(null);
            if ('paneId' in target) openHerdr(target.paneId, 'screen', true);
            else selectWorkspaceSession(target.folder, target.boardSessionId);
          }}
        />
      )}
      {paletteOpen && (
        <CommandPalette
          items={paletteItems}
          onRun={runPaletteItem}
          onClose={() => setPaletteOpen(false)}
        />
      )}
      {rolesOpen && (
        <RolesDialog client={client} state={state} onClose={() => setRolesOpen(false)} />
      )}
      {shortcutsOpen && <ShortcutsSheet isMac={IS_MAC} onClose={() => setShortcutsOpen(false)} />}
      {menu !== null && (
        <AgentContextMenu
          key={menu.token}
          client={client}
          state={state}
          request={menu}
          onClose={closeMenu}
          onSessionTab={openSessionTab}
          onHerdrTab={openHerdr}
          onSelectTask={selectTask}
          onSelectSession={selectSession}
          onOpenContract={openContract}
          onToggleMaximize={toggleDrawerMaximized}
          onToggleProject={toggleProject}
          onWorkDialog={setWorkDialog}
          onWorkItemAction={runWorkItemMenuAction}
          onSelectSquad={selectSquad}
          onSquadRemoved={closeRemovedSquad}
          projectStore={projectStore}
          onProjectNodeAction={runProjectNodeAction}
          onShare={setShareRequest}
        />
      )}
      <WorkDialogHost
        client={client}
        state={state}
        request={workDialog}
        onClose={() => setWorkDialog(null)}
      />
    </>
  );
}
