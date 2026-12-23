import './fleet.css';

import { useEffect, useMemo, useState } from 'react';

import type {
  FleetBranchActionMessage,
  FleetBranchAnalysis,
  FleetCommandRow,
  FleetLocalBranchSnapshot,
  FleetMachineSnapshot,
  FleetOverlapWarning,
  FleetPullRequest,
  FleetTaskCreateMessage,
} from '../../../../core/src/messages.js';
import { AgentFace } from '../components/AgentFace.js';
import { BusyNote } from '../components/BusyNote.js';
import { CompanyButton } from '../components/CompanyButton.js';
import { Icon } from '../components/Icon.js';
import { Chip, Group, IconButton, Page, RowWords, type Tone } from '../components/ui.js';
import { CleanupDialog } from './CleanupDialog.js';
import { openPendingTab } from './cloudLavish.js';
import { cloudNodeId } from './cloudNodes.js';
import {
  MAX_SESSIONS_PER_MACHINE,
  pickMachine,
  projectMachines,
  randomSuffix,
  slugFromPrompt,
} from './cloudTaskPick.js';
import { CloudTerminal } from './CloudTerminal.js';
import { FLEET_ACTION_LABEL } from './fleetActionLabel.js';
import { fleetStore } from './fleetClient.js';
import {
  createFleetDiffCommentSelector,
  type FleetDiffCommentSelection,
} from './fleetDiffComment.js';
import { type FleetState, useFleetState } from './fleetStore.js';
import { silenceLabel } from './machineSilence.js';
import { splitMachines } from './sleepingMachines.js';
import { SleepingMachinesDialog } from './SleepingMachinesDialog.js';

type TaskEngine = NonNullable<FleetTaskCreateMessage['engine']>;
/** "Phiên mới · Claude/omp cloud" from a right-click menu: which agent the request box should start with. */
export interface CloudRequest {
  readonly engine: TaskEngine;
  readonly token: number;
  /** The Project-tree node that was right-clicked: the sidebar opens the box and the session under it. */
  readonly nodeId?: string;
}

export function FleetView({ request = null }: { request?: CloudRequest | null }) {
  const fleet = useFleetState(fleetStore);
  const localBranches = fleet.snapshot?.localBranches ?? [];
  const branchAnalyses = fleet.snapshot?.branchAnalyses ?? [];
  const [sleepersOpen, setSleepersOpen] = useState(false);
  const [cleanupOpen, setCleanupOpen] = useState(false);
  const { awake, asleep } = splitMachines(fleet.snapshot?.machines ?? []);

  return (
    <Page
      title="Cloud"
      actions={
        <>
          <CompanyButton
            type="button"
            onClick={() => {
              if (!cleanupOpen) fleetStore.requestCleanupPlan();
              setCleanupOpen(!cleanupOpen);
            }}
          >
            Dọn & lên staging
          </CompanyButton>
          <IconButton icon="refresh" label="Làm mới" onClick={() => fleetStore.requestFleet()} />
        </>
      }
    >
      {fleet.terminal !== null && (
        <CloudTerminal
          key={fleet.terminal.terminalId}
          terminalId={fleet.terminal.terminalId}
          label={`${fleet.terminal.machine} / ${fleet.terminal.session}`}
          onClose={() => fleetStore.closeTerminal()}
          onReopen={fleetStore.reopenTerminal}
        />
      )}
      {cleanupOpen && (
        <CleanupDialog
          cleanup={fleet.cleanup}
          overlaps={fleet.snapshot?.overlaps ?? []}
          onRefresh={() => fleetStore.requestCleanupPlan()}
          onStart={(staging, junk) => fleetStore.startCleanup(staging, junk)}
          onClose={() => setCleanupOpen(false)}
        />
      )}
      <ActionStatus fleet={fleet} />
      {fleet.snapshot?.branchAnalysisPending && (
        <p role="status" className="ui-meta">
          Đang phân tích nhánh trong nền…
        </p>
      )}
      {fleet.snapshot?.hubError && (
        <p role="alert" className="ui-note" data-tone="warn">
          Hub không khả dụng: {fleet.snapshot.hubError}
        </p>
      )}
      {fleet.error !== null && (
        <p role="alert" className="ui-note" data-tone="warn">
          {fleet.error}
        </p>
      )}
      {localBranches.length > 0 && (
        <Group title="Nhánh cục bộ" count={localBranches.length}>
          <ul className="ui-list">
            {localBranches.map((branch) => {
              const analysis = branchAnalyses.find(
                (candidate) =>
                  candidate.checkout === branch.checkout && candidate.branch === branch.branch,
              );
              return (
                <LocalBranchRow
                  key={`${branch.checkout}\0${branch.branch}`}
                  branch={branch}
                  analysis={analysis}
                  busy={fleet.action !== null}
                />
              );
            })}
          </ul>
        </Group>
      )}
      {fleet.diff !== null && (
        <DiffPanel
          key={`${fleet.diff.machine}\0${fleet.diff.path}`}
          diff={fleet.diff}
          snapshot={fleet.snapshot}
          busy={fleet.action !== null}
        />
      )}
      {fleet.snapshot !== null && fleet.snapshot.machines.length > 0 && (
        <TaskForm
          machines={fleet.snapshot.machines}
          busy={fleet.action !== null}
          request={request}
        />
      )}
      {fleet.snapshot === null && fleet.latestRequestId !== null && (
        <p role="status" className="ui-meta">
          Đang tải danh sách máy Cloud…
        </p>
      )}
      {fleet.snapshot?.machines.length === 0 &&
        fleet.error === null &&
        fleet.snapshot?.hubError === undefined && (
          <p className="ui-meta">Hub chưa báo cáo máy nào.</p>
        )}
      {awake.length > 0 && (
        <div className="grid grid-cols-1 items-start gap-3 lg:grid-cols-2">
          {awake.map((machine) => (
            <MachineCard
              key={machine.agentId}
              machine={machine}
              analyses={branchAnalyses}
              busy={fleet.action !== null}
            />
          ))}
        </div>
      )}
      {asleep.length > 0 && (
        <CompanyButton type="button" className="self-start" onClick={() => setSleepersOpen(true)}>
          Máy đang ngủ <span className="ui-count">{asleep.length}</span>
        </CompanyButton>
      )}
      {sleepersOpen && asleep.length > 0 && (
        <SleepingMachinesDialog
          machines={asleep}
          wakingMachine={fleet.action?.kind === 'wake' ? fleet.action.machine : null}
          busy={fleet.action !== null}
          onClose={() => setSleepersOpen(false)}
        />
      )}
      {fleet.snapshot !== null && (
        <Group title="Cảnh báo trùng tệp" count={fleet.snapshot.overlaps.length}>
          {fleet.snapshot.overlaps.length === 0 ? (
            <p className="ui-meta">Chưa phát hiện tệp trùng lặp.</p>
          ) : (
            <ul className="ui-list">
              {fleet.snapshot.overlaps.map((overlap) => (
                <FleetOverlapItem key={`${overlap.repo}\0${overlap.path}`} overlap={overlap} />
              ))}
            </ul>
          )}
        </Group>
      )}
      {fleet.snapshot !== null && (
        <Group
          title="Lệnh từ xa"
          actions={
            <CompanyButton
              type="button"
              size="sm"
              disabled={fleet.action !== null}
              onClick={() => fleetStore.requestCommands()}
            >
              {fleet.commands === null ? 'Tải lịch sử' : 'Làm mới lịch sử'}
            </CompanyButton>
          }
        >
          <FleetCommandHistory commands={fleet.commands} />
        </Group>
      )}
    </Page>
  );
}

const COMMAND_STATE_LABEL: Record<FleetCommandRow['state'], { text: string; tone: Tone }> = {
  queued: { text: 'Đang chờ', tone: 'plain' },
  delivered: { text: 'Đang chạy', tone: 'warn' },
  success: { text: 'Thành công', tone: 'good' },
  failed: { text: 'Thất bại', tone: 'bad' },
  refused: { text: 'Bị từ chối', tone: 'bad' },
  expired: { text: 'Hết hạn', tone: 'plain' },
};

/** The hub's recent remote commands: what was asked, of which machine, how it ended and what the machine said. */
export function FleetCommandHistory({ commands }: { commands: readonly FleetCommandRow[] | null }) {
  if (commands === null) return <p className="ui-meta">Chưa tải lịch sử lệnh.</p>;
  if (commands.length === 0) return <p className="ui-meta">Chưa có lệnh nào.</p>;
  return (
    <ul className="ui-list">
      {commands.map((command) => {
        const state = COMMAND_STATE_LABEL[command.state];
        const target = command.branch ?? command.path;
        return (
          <li key={command.id} className="ui-row fleet-row">
            <RowWords
              name={<span className="font-mono">{command.verb}</span>}
              meta={
                <span className="font-mono" title={target}>
                  {command.machine}
                  {target === undefined ? '' : `  ${target}`}
                </span>
              }
            />
            <Chip tone={state.tone}>{state.text}</Chip>
            {command.detail !== undefined && (
              <p className="fleet-more text-xs break-words text-text-secondary">{command.detail}</p>
            )}
          </li>
        );
      })}
    </ul>
  );
}

const VERDICT_LABEL: Record<
  NonNullable<FleetOverlapWarning['verdict']>,
  { text: string; tone: Tone; title: string }
> = {
  conflict: {
    text: 'Git: xung đột',
    tone: 'bad',
    title: 'Git thật sự báo xung đột khi gộp hai bản chụp',
  },
  auto: {
    text: 'Git: tự gộp được',
    tone: 'good',
    title: 'Cùng tệp nhưng git tự gộp được, không cần sửa tay',
  },
  incomplete: {
    text: 'chưa quét hết',
    tone: 'warn',
    title: 'Chưa kiểm xong cặp này, chưa thể nói là an toàn',
  },
};

function VerdictBadge({ verdict }: { verdict: NonNullable<FleetOverlapWarning['verdict']> }) {
  const label = VERDICT_LABEL[verdict];
  return (
    <Chip tone={label.tone} title={label.title}>
      {label.text}
    </Chip>
  );
}

export function FleetOverlapItem({ overlap }: { overlap: FleetOverlapWarning }) {
  const machines = overlap.machines.join(', ');
  return (
    <li className="ui-row fleet-row">
      <RowWords
        lead={<Icon name="alert-triangle" />}
        name={
          <span className="font-mono" title={`${overlap.repo}/${overlap.path}`}>
            {overlap.repo}/{overlap.path}
          </span>
        }
        meta={<span title={`Máy: ${machines}`}>{machines}</span>}
      />
      <Chip tone="warn">{overlap.level === 'line' ? 'Trùng dòng' : 'Trùng tệp'}</Chip>
      {overlap.local ? <Chip>có phiên cục bộ</Chip> : null}
      {overlap.baseDiffers ? (
        <Chip tone="warn" title="Hai máy đang ở bản origin/main khác nhau nên số dòng chỉ gần đúng">
          khác nền
        </Chip>
      ) : null}
      {overlap.verdict ? <VerdictBadge verdict={overlap.verdict} /> : null}
      {overlap.detail ? (
        <p className="fleet-more font-mono text-xs break-all text-text-muted">{overlap.detail}</p>
      ) : null}
    </li>
  );
}

function LocalBranchRow({
  branch,
  analysis,
  busy,
}: {
  branch: FleetLocalBranchSnapshot;
  analysis?: FleetBranchAnalysis;
  busy: boolean;
}) {
  const pullRequest = branch.pullRequest;
  const sessionId = branch.sessionIds[0];
  return (
    <li className="ui-row fleet-row">
      <RowWords
        lead={
          sessionId === undefined ? (
            <Icon name="git-branch" />
          ) : (
            <AgentFace id={sessionId} tone="idle" />
          )
        }
        name={
          <span className="font-mono" title={branch.branch}>
            {branch.branch}
          </span>
        }
        meta={
          <span title={branch.checkout}>
            {branch.repo} <span className="font-mono">{branch.checkout}</span>
          </span>
        }
      />
      <BranchStatusBadges {...branch} />
      {pullRequest?.ci === 'red' && sessionId !== undefined && (
        <CompanyButton
          type="button"
          size="sm"
          disabled={busy}
          onClick={() =>
            fleetStore.sendLocalCiFailureComment(branch.checkout, sessionId, pullRequest)
          }
        >
          Gửi lỗi CI cho agent
        </CompanyButton>
      )}
      <BranchActions branch={branch} busy={busy} />
      {analysis !== undefined ? <BranchAnalysisDetails analysis={analysis} /> : null}
    </li>
  );
}

function BranchActions({ branch, busy }: { branch: FleetLocalBranchSnapshot; busy: boolean }) {
  if (branch.branch.toLowerCase() === 'main' || branch.branch.toLowerCase() === 'staging')
    return null;
  const run = (action: FleetBranchActionMessage['action']) => {
    if (action === 'push' && !window.confirm(`Đẩy nhánh ${branch.branch} lên origin?`)) return;
    if (action === 'delete-remote' && !window.confirm(`Xóa nhánh ${branch.branch} trên origin?`))
      return;
    fleetStore.runBranchAction({ action, checkout: branch.checkout, branch: branch.branch });
  };
  const pullRequest = branch.pullRequest;
  const closed = pullRequest?.state === 'merged' || pullRequest?.state === 'closed';

  return (
    <details className="relative">
      <summary
        aria-label={`Thao tác PR cho ${branch.branch}`}
        className="company-btn cursor-pointer"
      >
        PR
      </summary>
      <div
        role="group"
        aria-label={`Thao tác nhánh ${branch.branch}`}
        className="ui-menu absolute right-0 z-20 mt-1"
      >
        <button type="button" disabled={busy} onClick={() => run('push')} className="ui-menu-item">
          Đẩy nhánh
        </button>
        {pullRequest === undefined && (
          <button
            type="button"
            disabled={busy}
            onClick={() => run('create-draft')}
            className="ui-menu-item"
          >
            Mở PR nháp
          </button>
        )}
        {pullRequest?.state === 'open' && pullRequest.isDraft && (
          <button
            type="button"
            disabled={busy}
            onClick={() => run('ready')}
            className="ui-menu-item"
          >
            Sẵn sàng
          </button>
        )}
        {closed && (
          <button
            type="button"
            disabled={busy}
            onClick={() => run('delete-remote')}
            className="ui-menu-item"
            data-danger="true"
          >
            Xóa nhánh remote
          </button>
        )}
        <span className="px-2.5 py-1 text-xs text-text-muted">Gộp qua merge-lane</span>
      </div>
    </details>
  );
}

function BranchAnalysisDetails({ analysis }: { analysis: FleetBranchAnalysis }) {
  return (
    <div className="fleet-more flex flex-col gap-1 rounded-[10px] bg-bg px-2.5 py-2 text-xs text-text-muted">
      <div className="flex flex-wrap items-center gap-1.5">
        <span>So với origin/main: {analysis.changedFileCount} tệp</span>
        {analysis.modules.map((module) => (
          <Chip key={module.name} title="Module chính">
            {module.name} {module.count}
          </Chip>
        ))}
      </div>
      {analysis.changedFiles.length > 0 ? (
        <p className="font-mono break-all">{analysis.changedFiles.slice(0, 5).join(', ')}</p>
      ) : null}
      {analysis.overlaps.length === 0 ? (
        <p>Không có nhánh khác đang chạm cùng tệp.</p>
      ) : (
        <ul className="flex flex-col gap-0.5">
          {analysis.overlaps.map((overlap) => (
            <li key={overlap.branch} className="break-words">
              Trùng với {overlap.branch}: {overlap.files.join(', ')} (
              {overlap.mergeClean === false
                ? 'xung đột thật (merge-tree)'
                : overlap.mergeClean === true
                  ? 'merge-tree sạch'
                  : 'chưa xác minh được (thay đổi chưa commit hoặc thiếu ref)'}
              )
            </li>
          ))}
        </ul>
      )}
      <p className="text-text">Đề xuất: {analysis.suggestion}</p>
    </div>
  );
}

function ActionStatus({ fleet }: { fleet: FleetState }) {
  if (fleet.action !== null) {
    const { kind, machine, session, startedAt } = fleet.action;
    const what = FLEET_ACTION_LABEL[kind];
    return (
      <BusyNote
        text={
          kind === 'branch'
            ? `${what} ${session}…`
            : `${what} trên ${machine} (${session})… máy đang ngủ thì mất 1–2 phút.`
        }
        since={startedAt}
        onCancel={fleetStore.cancelAction}
      />
    );
  }
  if (fleet.actionError !== null) {
    return (
      <p role="alert" className="ui-note" data-tone="warn">
        {fleet.actionError}
      </p>
    );
  }
  if (fleet.createdTask !== null) {
    const { machine, session } = fleet.createdTask;
    return (
      <p className="ui-note">
        <AgentFace id={cloudNodeId(machine, session)} tone="working" cloud size="sm" />
        <span className="min-w-0 flex-1">
          Đã giao việc: Claude đang chạy trong phiên <span className="font-mono">{session}</span>{' '}
          trên {machine}.
        </span>
        <CompanyButton
          type="button"
          size="sm"
          onClick={() => fleetStore.openTerminal(machine, session)}
        >
          Mở terminal
        </CompanyButton>
      </p>
    );
  }
  return null;
}

const AUTO = '';

const TASK_REPOS = [
  { value: 'all', label: 'Cả 3 repo' },
  { value: 'backend', label: 'Chỉ Backend' },
  { value: 'web', label: 'Chỉ Web' },
  { value: 'app', label: 'Chỉ App' },
] as const;

/**
 * "Tạo Claude cloud": type the request, press the button. By default the board picks the least busy project
 * machine (below 3 agents), all three repositories, and a task name made from the request; "Tùy chọn" overrides.
 */
function TaskForm({
  machines,
  busy,
  request,
}: {
  machines: readonly FleetMachineSnapshot[];
  busy: boolean;
  request: CloudRequest | null;
}) {
  const [engine, setEngine] = useState<TaskEngine>('claude');
  // A new right-click request chooses the agent again, even when the same one was chosen before.
  useEffect(() => {
    if (request !== null) setEngine(request.engine);
  }, [request]);
  const agentName = engine === 'omp' ? 'omp' : 'Claude';
  const [machine, setMachine] = useState(AUTO);
  const [repo, setRepo] = useState<(typeof TASK_REPOS)[number]['value']>('all');
  const [slug, setSlug] = useState('');
  const [prompt, setPrompt] = useState('');
  const candidates = projectMachines(machines, repo);
  const target = machine === AUTO ? pickMachine(machines, repo) : machine;
  const slugOk = slug === '' || /^[a-z0-9][a-z0-9-]{0,39}$/.test(slug);
  const ready = !busy && target !== null && slugOk && prompt.trim() !== '';
  const load = candidates.find((pick) => pick.machine === target);

  return (
    <form
      id="tao-claude-cloud"
      className="ui-group"
      onSubmit={(event) => {
        event.preventDefault();
        if (!ready || target === null) return;
        fleetStore.createTask({
          machine: target,
          repo,
          slug: slug || slugFromPrompt(prompt, randomSuffix()),
          prompt,
          engine,
        });
        setPrompt('');
        setSlug('');
      }}
    >
      <textarea
        aria-label={`Tạo ${agentName} cloud`}
        className="ui-input"
        rows={3}
        maxLength={20000}
        placeholder="Việc cần làm…"
        title="Ví dụ: Sửa lỗi xếp sân đôi khi đổi giờ thi đấu"
        value={prompt}
        onChange={(event) => setPrompt(event.target.value)}
      />
      <div className="flex flex-wrap items-center gap-2">
        <p className="min-w-0 flex-1 text-xs text-text-muted">
          {target === null
            ? candidates.length === 0
              ? `Chưa có máy nào ${repo === 'all' ? 'đủ 3 repo đồ án' : 'có repo này'}.`
              : `Cả ${candidates.length} máy đều đã chạy đủ ${MAX_SESSIONS_PER_MACHINE} việc. Đợi một việc xong hoặc chọn máy trong Tùy chọn.`
            : `Trên ${target}${load ? ` (${load.sessions}/${MAX_SESSIONS_PER_MACHINE} việc)` : ''}, ${TASK_REPOS.find((item) => item.value === repo)?.label ?? repo}`}
        </p>
        <CompanyButton type="submit" variant="accent" disabled={!ready}>
          Tạo {agentName} cloud
        </CompanyButton>
      </div>
      <details className="text-xs text-text-muted">
        <summary className="cursor-pointer" title="Agent, máy, repo, tên việc">
          Tùy chọn
        </summary>
        <div className="mt-2 grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-4">
          <label className="ui-field">
            Agent
            <select
              className="ui-input"
              value={engine}
              onChange={(event) => setEngine(event.target.value === 'omp' ? 'omp' : 'claude')}
            >
              <option value="claude">Claude</option>
              <option value="omp">omp</option>
            </select>
          </label>
          <label className="ui-field">
            Máy
            <select
              className="ui-input"
              value={machine}
              onChange={(event) => setMachine(event.target.value)}
            >
              <option value={AUTO}>Tự chọn máy rảnh nhất</option>
              {candidates.map((pick) => (
                <option key={pick.machine} value={pick.machine}>
                  {pick.machine} ({pick.sessions}/{MAX_SESSIONS_PER_MACHINE} việc)
                </option>
              ))}
            </select>
          </label>
          <label className="ui-field">
            Repo
            <select
              className="ui-input"
              value={repo}
              onChange={(event) =>
                setRepo(
                  TASK_REPOS.find((item) => item.value === event.target.value)?.value ?? 'all',
                )
              }
            >
              {TASK_REPOS.map((item) => (
                <option key={item.value} value={item.value}>
                  {item.label}
                </option>
              ))}
            </select>
          </label>
          <label className="ui-field">
            Tên việc
            <input
              className="ui-input font-mono"
              value={slug}
              maxLength={40}
              placeholder="tự đặt"
              title="Để trống: tự đặt từ nội dung. Ví dụ: sua-xep-san-ab12"
              onChange={(event) => setSlug(event.target.value.toLowerCase())}
            />
          </label>
        </div>
      </details>
    </form>
  );
}

function formatIdle(seconds: number): string {
  if (seconds < 60) return 'vừa hoạt động';
  if (seconds < 3600) return `rảnh ${Math.floor(seconds / 60)} phút`;
  return `rảnh ${Math.floor(seconds / 3600)} giờ`;
}

const FLEET_PR_STATE_LABEL: Record<FleetPullRequest['state'], string> = {
  open: 'Mở',
  merged: 'Đã gộp',
  closed: 'Đóng',
};

const FLEET_CI_LABEL: Record<FleetPullRequest['ci'], string> = {
  green: 'CI xanh',
  red: 'CI đỏ',
  running: 'CI đang chạy',
  none: '',
};

const FLEET_CI_TONE: Record<FleetPullRequest['ci'], Tone> = {
  green: 'good',
  red: 'bad',
  running: 'warn',
  none: 'plain',
};

function BranchStatusBadges({
  branch,
  ahead,
  behind,
  pullRequest,
}: Pick<FleetLocalBranchSnapshot, 'branch' | 'ahead' | 'behind' | 'pullRequest'>) {
  return (
    <span className="flex min-w-0 flex-wrap items-center gap-1">
      <Chip title="Số commit hơn/kém origin">
        +{ahead} −{behind}
      </Chip>
      {pullRequest && (
        <a
          className="ui-chip hover:text-accent"
          data-tone={FLEET_CI_TONE[pullRequest.ci]}
          href={pullRequest.url}
          target="_blank"
          rel="noreferrer"
          title={`${branch}, ${pullRequest.url}`}
        >
          <span>
            PR #{pullRequest.number}{' '}
            {pullRequest.isDraft ? 'Nháp' : FLEET_PR_STATE_LABEL[pullRequest.state]}
            {pullRequest.ci === 'none' ? null : `, ${FLEET_CI_LABEL[pullRequest.ci]}`}
          </span>
        </a>
      )}
    </span>
  );
}

const SILENCE_TICK_MS = 60_000;

function MachineCard({
  machine,
  analyses,
  busy,
}: {
  machine: FleetMachineSnapshot;
  analyses: readonly FleetBranchAnalysis[];
  busy: boolean;
}) {
  const lastSeen = new Intl.DateTimeFormat('vi-VN', {
    dateStyle: 'short',
    timeStyle: 'short',
  }).format(machine.receivedAt);
  // The clock ticks once a minute so a silence label keeps growing without a new report.
  const [nowMs, setNowMs] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNowMs(Date.now()), SILENCE_TICK_MS);
    return () => clearInterval(timer);
  }, []);
  const silence = silenceLabel(machine.state, machine.receivedAt, nowMs);

  const sessions = machine.tmuxSessions ?? [];
  const lavishSessions = machine.lavishSessions ?? [];

  return (
    <Group
      title={
        <span className="font-mono" title={`Lần cuối thấy: ${lastSeen}`}>
          {machine.agentId}
        </span>
      }
      actions={
        <Chip tone={machine.state === 'stale' ? 'warn' : 'plain'} title={silence.text}>
          {silence.text}
        </Chip>
      }
    >
      <div className="flex flex-wrap items-center gap-1.5 text-xs text-text-muted">
        <span>Lần cuối thấy: {lastSeen}</span>
        <Chip>{machine.sessionCount} phiên</Chip>
        <Chip>{machine.engines.length > 0 ? machine.engines.join(', ') : 'không có engine'}</Chip>
        {machine.diskFreeGb !== undefined && (
          <Chip tone={machine.diskFreeGb < 3 ? 'warn' : 'plain'}>
            đĩa trống {machine.diskFreeGb} GB
          </Chip>
        )}
        {machine.skillStale === true && (
          <Chip
            tone="warn"
            title="Skill, luật hoặc plugin trên máy này chưa theo bản đồng bộ mới nhất"
          >
            bản cũ, cần đồng bộ
          </Chip>
        )}
      </div>
      {(sessions.length > 0 || lavishSessions.length > 0) && (
        <ul className="ui-list">
          {sessions.map((session) => (
            <li key={session.name} className="ui-row">
              <RowWords
                lead={
                  <AgentFace
                    id={cloudNodeId(machine.agentId, session.name)}
                    tone={machine.state === 'stale' ? 'parked' : 'idle'}
                    cloud
                  />
                }
                name={<span className="font-mono">{session.name}</span>}
                meta={
                  <span title={session.branch}>
                    {formatIdle(session.idleSeconds)}
                    {session.attached ? ', có người đang xem' : ''}
                    {session.command ? `  ${session.command}` : ''}
                    {session.branch ? <span className="font-mono"> {session.branch}</span> : null}
                  </span>
                }
              />
              <IconButton
                icon="terminal"
                label="Mở terminal"
                disabled={busy}
                onClick={() => fleetStore.openTerminal(machine.agentId, session.name)}
              />
            </li>
          ))}
          {lavishSessions.map((session) => (
            <li key={session.key} className="ui-row">
              <RowWords
                lead={<Icon name="file-text" />}
                name="Lavish"
                meta={
                  <span className="font-mono" title={session.file}>
                    {shortPath(session.file)}
                  </span>
                }
              />
              <IconButton
                icon="external"
                label="Mở Lavish"
                disabled={busy}
                onClick={() =>
                  fleetStore.openLavish(machine.agentId, session.key, openPendingTab())
                }
              />
            </li>
          ))}
        </ul>
      )}
      {machine.repos.length > 0 ? (
        <ul className="ui-list">
          {machine.repos.map((repo, index) => {
            const path = repo.path;
            const pullRequest = repo.pullRequest;
            const analysis = analyses.find(
              (candidate) =>
                candidate.machine === machine.agentId &&
                candidate.path === path &&
                candidate.branch === repo.branch,
            );
            const ciSession =
              path === undefined
                ? undefined
                : (machine.tmuxSessions ?? []).find(
                    (session) =>
                      session.branch === repo.branch &&
                      typeof session.cwd === 'string' &&
                      (session.cwd === path || session.cwd.startsWith(`${path}/`)),
                  );
            const delivery = deliveryLabel(repo);
            return (
              <li key={`${repo.name}-${repo.branch}-${index}`} className="ui-row fleet-row">
                <RowWords
                  lead={<Icon name="git-branch" />}
                  name={repo.name}
                  meta={
                    <span className="font-mono" title={repo.branch}>
                      {repo.branch}
                    </span>
                  }
                />
                <BranchStatusBadges {...repo} />
                <Chip tone={repo.dirtyCount > 0 ? 'warn' : 'plain'}>
                  {repo.dirtyCount} tệp thay đổi
                </Chip>
                {pullRequest?.ci === 'red' &&
                  machine.state === 'online' &&
                  ciSession !== undefined &&
                  path !== undefined && (
                    <CompanyButton
                      type="button"
                      size="sm"
                      disabled={busy}
                      onClick={() =>
                        fleetStore.sendCloudComment({
                          machine: machine.agentId,
                          path,
                          session: ciSession.name,
                          branch: repo.branch,
                          file: `CI / PR #${pullRequest.number}`,
                          line: 1,
                          snippet: pullRequest.failedChecks.join('\n').slice(0, 1200),
                          content: `CI đỏ · PR #${pullRequest.number} · ${pullRequest.url}. Hãy xử lý lỗi CI; không tự gộp.`,
                        })
                      }
                    >
                      Gửi lỗi CI cho agent
                    </CompanyButton>
                  )}
                {path ? (
                  <IconButton
                    icon="diff"
                    label="Xem thay đổi"
                    disabled={busy}
                    onClick={() => fleetStore.requestDiff(machine.agentId, path)}
                  />
                ) : null}
                {delivery !== '' && (
                  <p
                    className={`fleet-more text-xs ${
                      repo.merged === true && repo.dirtyCount === 0
                        ? 'text-status-success'
                        : 'text-text-muted'
                    }`}
                  >
                    {delivery}
                  </p>
                )}
                {analysis !== undefined ? <BranchAnalysisDetails analysis={analysis} /> : null}
              </li>
            );
          })}
        </ul>
      ) : (
        <p className="ui-meta">Chưa có repository được báo cáo.</p>
      )}
    </Group>
  );
}

/** `/data/home/wt/backend-x/.lavish/plan.html` -> `backend-x/.lavish/plan.html`. */
function shortPath(file: string): string {
  return file.replace(/^\/data\/home\/(wt\/)?/, '');
}

function diffLineClass(line: string): string {
  if (line.startsWith('###')) return 'font-semibold text-text';
  if (line.startsWith('+') && !line.startsWith('+++')) return 'text-status-success';
  if (line.startsWith('-') && !line.startsWith('---')) return 'text-warning';
  if (line.startsWith('@@')) return 'text-accent';
  return 'text-text-secondary';
}

/** Rendering is one element per line: cap it so a huge diff cannot freeze the board. */
const DIFF_MAX_LINES = 4000;

function DiffPanel({
  diff,
  snapshot,
  busy,
}: {
  diff: NonNullable<FleetState['diff']>;
  snapshot: FleetState['snapshot'];
  busy: boolean;
}) {
  const lines = diff.text.split('\n');
  const shown = lines.slice(0, DIFF_MAX_LINES);
  const selector = useMemo(() => createFleetDiffCommentSelector(diff.text), [diff.text]);
  const [selection, setSelection] = useState<FleetDiffCommentSelection | null>(null);
  const [selectedRange, setSelectedRange] = useState<{
    readonly start: number;
    readonly end: number;
  } | null>(null);
  const [anchor, setAnchor] = useState<number | null>(null);
  const [content, setContent] = useState('');
  const machine = snapshot?.machines.find((item) => item.agentId === diff.machine);
  const repo = machine?.repos.find((item) => item.path === diff.path);
  const commentSession =
    machine === undefined || repo === undefined
      ? undefined
      : (machine.tmuxSessions ?? []).find(
          (session) =>
            session.branch === repo.branch &&
            typeof session.cwd === 'string' &&
            (session.cwd === diff.path || session.cwd.startsWith(`${diff.path}/`)),
        );
  const canComment =
    machine?.state === 'online' &&
    repo !== undefined &&
    commentSession !== undefined &&
    selection !== null &&
    content.trim() !== '' &&
    !busy;

  function selectLine(index: number, shift: boolean): void {
    const start = shift && anchor !== null ? anchor : index;
    const next = selector.select(start, index);
    if (next === null) return;
    setAnchor(start);
    setSelection(next);
    setSelectedRange({ start: Math.min(start, index), end: Math.max(start, index) });
  }

  function sendComment(): void {
    if (
      !canComment ||
      machine === undefined ||
      repo?.path === undefined ||
      commentSession === undefined ||
      selection === null
    ) {
      return;
    }
    fleetStore.sendCloudComment({
      machine: machine.agentId,
      path: repo.path,
      session: commentSession.name,
      branch: repo.branch,
      file: selection.file,
      line: selection.line,
      snippet: selection.snippet,
      content,
    });
  }

  return (
    <Group
      label="Thay đổi trên máy cloud"
      title={
        <span className="font-mono" title={`${diff.machine}: ${diff.path}`}>
          {diff.machine} {diff.path}
        </span>
      }
      actions={
        <>
          {diff.truncated ? <Chip tone="warn">Đã cắt bớt (quá 300 KB)</Chip> : null}
          <IconButton icon="close" label="Đóng" onClick={() => fleetStore.closeDiff()} />
        </>
      }
    >
      <pre className="ui-code max-h-[50vh]">
        {shown.map((line, index) => {
          const canSelect = selector.select(index) !== null;
          const selected =
            selectedRange !== null && index >= selectedRange.start && index <= selectedRange.end;
          return (
            <button
              key={index}
              type="button"
              disabled={!canSelect}
              aria-pressed={selected}
              onClick={(event) => selectLine(index, event.shiftKey)}
              className={`block w-full bg-transparent text-left font-mono text-xs leading-5 ${diffLineClass(line)} ${
                canSelect ? 'cursor-pointer hover:bg-accent/10' : 'cursor-default'
              } ${selected ? 'bg-accent/15' : ''}`}
            >
              {line || ' '}
            </button>
          );
        })}
        {lines.length > shown.length ? (
          <div className="text-warning">
            … còn {lines.length - shown.length} dòng. Xem đủ bằng git diff trong terminal.
          </div>
        ) : null}
      </pre>
      <p className="ui-meta" title="Shift+click để chọn một đoạn trong cùng tệp">
        {selection === null ? (
          'Chọn dòng để nhận xét, Shift+click chọn một đoạn'
        ) : (
          <span className="font-mono">
            {selection.file}:{selection.line}
          </span>
        )}
      </p>
      <textarea
        aria-label="Bình luận về diff"
        rows={3}
        maxLength={4_000}
        value={content}
        onChange={(event) => setContent(event.currentTarget.value)}
        className="ui-input"
        placeholder="Bình luận gửi phiên cloud…"
      />
      {machine?.state === 'online' && commentSession === undefined ? (
        <p className="ui-note" data-tone="warn">
          Không có phiên tmux đang mở trên nhánh này để nhận bình luận.
        </p>
      ) : null}
      <CompanyButton
        type="button"
        variant="accent"
        className="self-end"
        disabled={!canComment}
        onClick={sendComment}
      >
        Gửi bình luận
      </CompanyButton>
    </Group>
  );
}

/** Same three steps the local board shows: only on the branch, on staging, in main. */
/** Status of the committed HEAD; uncommitted edits are called out so they are not read as delivered. */
function deliveryLabel(repo: FleetMachineSnapshot['repos'][number]): string {
  const step =
    repo.merged === true
      ? 'đã vào main'
      : repo.staged === true
        ? 'đã lên staging'
        : repo.merged === false
          ? 'chỉ trên nhánh'
          : '';
  if (step === '' || repo.dirtyCount === 0) return step;
  return `${step} (phần đã commit) · còn ${repo.dirtyCount} tệp chưa commit`;
}
