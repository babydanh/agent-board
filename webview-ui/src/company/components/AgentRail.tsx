/**
 * AgentRail: the collapsed sidebar, drawn from the same project tree. Each project
 * opens with a short marker: its name cut to a few characters, the full name in
 * the tooltip. Clicking the marker folds or opens the
 * project. An open project lists one face per agent, the ones that wait on the
 * user first, and one "+N" badge for its parked sessions; a folded project shows a
 * single summary. A badge's tooltip carries its name, status and summary. A repo's
 * hibernated sessions follow its agents as sleeping faces.
 */
import { useRef } from 'react';

import { type AgentMenuRequest, type AgentMenuSubject } from '../agentMenu.js';
import {
  activityCounts,
  agentTooltip,
  herdrTooltip,
  type SleepingRow,
  sleepingTooltip,
} from '../agentSidebarView.js';
import {
  buildProjectTree,
  buildRailTree,
  projectAgentTotal,
  type ProjectNode,
  type RailEntry,
  shortProjectName,
} from '../agentTree.js';
import type { CompanyViewState } from '../companyState.js';
import { COMPANY_RAIL_WIDTH_PX } from '../constants.js';
import type { PreviewTarget } from '../terminalPreview.js';
import { previewTriggers, useTerminalPreview } from '../terminalPreviewActions.js';
import { useAgentMenuGestures } from '../useAgentMenuGestures.js';
import { useFlightLayout } from '../useFlightLayout.js';
import { useNow } from '../useNow.js';
import { ActivityStack } from './ActivityCounts.js';
import { AgentFace } from './AgentFace.js';
import type { DotTone } from './StatusDot.js';
import { IconButton } from './ui.js';

/** One agent of the rail: its face, on the tone of what is chosen while its drawer is open. */
const RAIL_BADGE_CLASS =
  'touch-target flex h-11 w-11 shrink-0 cursor-pointer items-center justify-center rounded-[12px] hover:bg-hover aria-pressed:bg-selected';

export interface AgentRailProps {
  state: CompanyViewState;
  /** The session the drawer shows, so its badge reads as selected. */
  selectedSessionId: string | null;
  /** The herdr pane the drawer shows, so its badge reads as selected. */
  selectedPaneId: string | null;
  /** The keys of the projects the user folded. */
  collapsedProjects: ReadonlySet<string>;
  /** Expands the sidebar back to its full width. */
  onExpand: () => void;
  onSelectSession: (sessionId: string) => void;
  onSelectWorkspaceSession: (path: string, sessionId: string) => void;
  onOpenHerdr: (paneId: string) => void;
  onOpenSleeping: (paneId: string) => void;
  onToggleProject: (key: string) => void;
  onMenu: (request: AgentMenuRequest) => void;
}

export function AgentRail({
  state,
  selectedSessionId,
  selectedPaneId,
  collapsedProjects,
  onExpand,
  onSelectSession,
  onSelectWorkspaceSession,
  onOpenHerdr,
  onOpenSleeping,
  onToggleProject,
  onMenu,
}: AgentRailProps) {
  const now = useNow();
  const listRef = useRef<HTMLDivElement>(null);
  useFlightLayout(listRef);
  const tree = buildProjectTree(state, now, collapsedProjects);
  const entries = buildRailTree(tree.projects);
  const loadedGroups = tree.projects
    .filter((project) => project.active)
    .flatMap((project) => project.groups);
  const counts = activityCounts(loadedGroups, tree.herdr);

  return (
    <aside
      aria-label="Đàn agent (thu gọn)"
      data-testid="agent-rail"
      className="flex h-full shrink-0 flex-col items-center bg-panel"
      style={{ width: `${COMPANY_RAIL_WIDTH_PX}px` }}
    >
      <IconButton
        icon="chevron-right"
        label="Mở rộng đàn agent"
        title="Mở rộng đàn agent (Ctrl+B)"
        className="mt-1"
        onClick={onExpand}
      />
      <ActivityStack counts={counts} />
      <div
        ref={listRef}
        className="flex min-h-0 flex-1 flex-col items-center gap-1 overflow-y-auto py-2"
      >
        {entries.map((entry, index) => (
          <RailEntryView
            key={railKey(entry, index)}
            entry={entry}
            index={index}
            selectedSessionId={selectedSessionId}
            selectedPaneId={selectedPaneId}
            onExpand={onExpand}
            onSelectSession={onSelectSession}
            onSelectWorkspaceSession={onSelectWorkspaceSession}
            onOpenHerdr={onOpenHerdr}
            onOpenSleeping={onOpenSleeping}
            onToggleProject={onToggleProject}
            onMenu={onMenu}
          />
        ))}
      </div>
    </aside>
  );
}

/** A stable key per entry; a break has no identity of its own, so it keeps its position. */
function railKey(entry: RailEntry, index: number): string {
  switch (entry.kind) {
    case 'project':
      return `project:${entry.project.key}`;
    case 'summary':
      return `summary:${entry.project.key}`;
    case 'session':
      return `session:${entry.row.sessionId}`;
    case 'remoteSession':
      return `remote:${entry.row.sessionId}`;
    case 'pane':
      return `pane:${entry.row.paneId}`;
    case 'sleeping':
      return `sleeping:${entry.row.paneId}`;
    case 'parked':
      return `parked:${entry.projectKey}`;
    case 'break':
      return `break:${index}`;
  }
}

function RailEntryView({
  entry,
  index,
  selectedSessionId,
  selectedPaneId,
  onExpand,
  onSelectSession,
  onSelectWorkspaceSession,
  onOpenHerdr,
  onOpenSleeping,
  onToggleProject,
  onMenu,
}: {
  entry: RailEntry;
  index: number;
  selectedSessionId: string | null;
  selectedPaneId: string | null;
  onExpand: () => void;
  onSelectSession: (sessionId: string) => void;
  onSelectWorkspaceSession: (path: string, sessionId: string) => void;
  onOpenHerdr: (paneId: string) => void;
  onOpenSleeping: (paneId: string) => void;
  onToggleProject: (key: string) => void;
  onMenu: (request: AgentMenuRequest) => void;
}) {
  switch (entry.kind) {
    case 'project':
      return (
        <ProjectMarker
          project={entry.project}
          index={index}
          onToggle={() => onToggleProject(entry.project.key)}
          onMenu={onMenu}
        />
      );
    case 'summary':
      return (
        <div
          data-testid={`rail-summary-${entry.project.key}`}
          title={`${entry.project.name}: ${projectAgentTotal(entry.project.counts)} agent`}
          className="flex h-7 w-11 shrink-0 items-center justify-center gap-1 rounded-[9px] bg-raised text-2xs font-semibold text-text-secondary"
        >
          <span>{projectAgentTotal(entry.project.counts)}</span>
          {entry.project.counts.needs > 0 && (
            <span className="text-warning">{entry.project.counts.needs}?</span>
          )}
        </div>
      );
    case 'session':
      return (
        <RailBadge
          testId={`rail-session-${entry.row.code}`}
          faceId={entry.row.sessionId}
          flightKey={`session:${entry.row.sessionId}`}
          index={index}
          tone={entry.row.tone}
          title={agentTooltip(entry.row)}
          preview={{ kind: 'session', sessionId: entry.row.sessionId }}
          selected={entry.row.sessionId === selectedSessionId}
          onClick={() => onSelectSession(entry.row.sessionId)}
          menu={{ kind: 'session', sessionId: entry.row.sessionId, drawer: null }}
          onMenu={onMenu}
        />
      );
    case 'remoteSession':
      return (
        <RailBadge
          testId={`rail-folder-session-${entry.row.code}`}
          faceId={entry.row.sessionId}
          flightKey={`session:${entry.row.sessionId}`}
          index={index}
          tone={entry.row.tone}
          title={agentTooltip(entry.row)}
          selected={false}
          onClick={() => onSelectWorkspaceSession(entry.path, entry.row.sessionId)}
          menu={{ kind: 'project', project: entry.project }}
          onMenu={onMenu}
        />
      );
    case 'pane':
      return (
        <RailBadge
          testId={`rail-pane-${entry.row.paneId}`}
          faceId={entry.row.paneId}
          flightKey={`pane:${entry.row.paneId}`}
          index={index}
          tone={entry.row.tone}
          title={herdrTooltip(entry.row)}
          preview={{ kind: 'herdr', paneId: entry.row.paneId }}
          selected={entry.row.paneId === selectedPaneId}
          onClick={() => onOpenHerdr(entry.row.paneId)}
          menu={{ kind: 'herdr', paneId: entry.row.paneId, drawer: null }}
          onMenu={onMenu}
        />
      );
    case 'sleeping':
      return (
        <RailSleepingBadge
          row={entry.row}
          index={index}
          selected={entry.row.paneId === selectedPaneId}
          onOpen={() => onOpenSleeping(entry.row.paneId)}
          onMenu={onMenu}
        />
      );
    case 'parked':
      return (
        <button
          type="button"
          onClick={onExpand}
          aria-label={`${entry.count} agent đã tạm trữ`}
          title={`${entry.count} agent tạm trữ · mở rộng để xem`}
          data-testid="rail-parked"
          className="touch-target flex h-7 w-11 shrink-0 cursor-pointer items-center justify-center rounded-[9px] bg-raised text-2xs text-text-muted hover:bg-hover hover:text-text"
        >
          +{entry.count}
        </button>
      );
    case 'break':
      return <div aria-hidden="true" className="h-2" />;
  }
}

/** A project's marker: its short name, a coloured tick, and the fold it toggles. */
function ProjectMarker({
  project,
  index,
  onToggle,
  onMenu,
}: {
  project: ProjectNode;
  index: number;
  onToggle: () => void;
  onMenu: (request: AgentMenuRequest) => void;
}) {
  const gestures = useAgentMenuGestures<HTMLButtonElement>({ kind: 'project', project }, onMenu);
  return (
    <button
      type="button"
      onClick={onToggle}
      {...gestures}
      aria-expanded={!project.collapsed}
      aria-label={project.name}
      title={`${project.name} · ${project.tooltip}`}
      data-testid={`rail-project-${project.key}`}
      data-flight-key={`project:${project.key}`}
      data-lane="rail"
      data-index={index}
      className="touch-target w-full min-w-0 cursor-pointer truncate rounded-[8px] px-1 py-0.5 text-center text-2xs text-text-muted hover:bg-hover hover:text-text"
    >
      {shortProjectName(project.name)}
    </button>
  );
}

function RailBadge({
  testId,
  faceId,
  flightKey,
  index,
  tone,
  title,
  selected,
  onClick,
  menu,
  onMenu,
  preview,
}: {
  testId: string;
  /** What its face is coloured by. */
  faceId: string;
  /** The key the board's motion follows this badge by. */
  flightKey: string;
  index: number;
  tone: DotTone;
  title: string;
  selected: boolean;
  onClick: () => void;
  /** What a long press or right click opens the menu on. */
  menu: AgentMenuSubject;
  onMenu: (request: AgentMenuRequest) => void;
  /** The row a hover preview opens for; absent when the row has no live terminal. */
  preview?: PreviewTarget;
}) {
  const actions = useTerminalPreview();
  const gestures = useAgentMenuGestures<HTMLButtonElement>(
    menu,
    onMenu,
    preview === undefined ? undefined : () => actions.press(preview),
  );
  return (
    <button
      type="button"
      onClick={onClick}
      {...(preview === undefined ? {} : previewTriggers(actions, preview))}
      {...gestures}
      aria-pressed={selected}
      aria-label={title}
      title={title}
      data-testid={testId}
      data-flight-key={flightKey}
      data-lane="rail"
      data-index={index}
      className={RAIL_BADGE_CLASS}
    >
      <AgentFace id={faceId} tone={tone} size="lg" />
    </button>
  );
}

/**
 * A hibernated session's badge: dimmed, with the sleep glyph where a status dot would be.
 * Its tooltip names the session, when it slept and the file it resumes from.
 */
function RailSleepingBadge({
  row,
  index,
  selected,
  onOpen,
  onMenu,
}: {
  row: SleepingRow;
  index: number;
  selected: boolean;
  onOpen: () => void;
  onMenu: (request: AgentMenuRequest) => void;
}) {
  const actions = useTerminalPreview();
  const sleepingTarget: PreviewTarget = { kind: 'herdr', paneId: row.paneId };
  const gestures = useAgentMenuGestures<HTMLButtonElement>(
    { kind: 'sleeping', paneId: row.paneId, drawer: null },
    onMenu,
    () => actions.press(sleepingTarget),
  );
  const title = sleepingTooltip(row);
  return (
    <button
      type="button"
      onClick={onOpen}
      {...previewTriggers(actions, sleepingTarget)}
      {...gestures}
      aria-pressed={selected}
      aria-label={title}
      title={title}
      data-testid={`rail-sleeping-${row.paneId}`}
      data-flight-key={`sleeping:${row.paneId}`}
      data-lane="rail"
      data-index={index}
      className={RAIL_BADGE_CLASS}
    >
      <AgentFace id={row.paneId} tone="parked" size="lg" />
    </button>
  );
}
