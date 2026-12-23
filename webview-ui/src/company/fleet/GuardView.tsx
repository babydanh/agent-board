import './fleet.css';

import type {
  FleetMachineSnapshot,
  FleetSnapshotMessage,
  GitGuardReport,
  GitGuardRisk,
  GitGuardWorktree,
} from '../../../../core/src/messages.js';
import { Chip, Group, IconButton, Page, RowWords } from '../components/ui.js';
import { fleetStore } from './fleetClient.js';
import { useFleetState } from './fleetStore.js';
import { classifyWorktreeShelf, type WorktreeShelfCategory } from './worktreeShelf.js';

interface GuardSource {
  readonly machine: string;
  readonly report: GitGuardReport;
  readonly activePaths: readonly string[];
  readonly activeBranches: readonly string[];
  readonly activeTaskSlugs: readonly string[];
}

interface ShelfEntry {
  readonly machine: string;
  readonly repo: string;
  readonly worktree: GitGuardWorktree;
  readonly category: WorktreeShelfCategory;
}

const RISK_LABELS: Record<GitGuardRisk['kind'], string> = {
  unpushed: 'Commit chưa đẩy',
  dirty: 'Tệp chưa lưu vào commit',
  stash: 'Stash đang giữ thay đổi',
  op: 'Git chưa hoàn tất thao tác',
  prunable: 'Worktree đã mất thư mục',
  detached: 'Commit không thuộc nhánh',
};

function sources(snapshot: FleetSnapshotMessage): GuardSource[] {
  return [
    ...(snapshot.localGuard === undefined
      ? []
      : [
          {
            machine: 'local',
            report: snapshot.localGuard,
            activePaths: snapshot.localActivePaths ?? [],
            activeBranches: snapshot.localActiveBranches ?? [],
            activeTaskSlugs: [],
          },
        ]),
    ...snapshot.machines.flatMap((machine) =>
      machine.guard === undefined ? [] : [cloudSource(machine, machine.guard)],
    ),
  ];
}

function cloudSource(machine: FleetMachineSnapshot, report: GitGuardReport): GuardSource {
  return {
    machine: machine.agentId,
    report,
    activePaths: machine.activePaths ?? [],
    activeBranches: machine.activeBranches ?? [],
    activeTaskSlugs: machine.activeTaskSlugs ?? [],
  };
}

function pathKey(path: string): string {
  return path.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
}

function scanTime(value: string): string {
  const timestamp = Date.parse(value);
  return Number.isFinite(timestamp) ? new Date(timestamp).toLocaleString('vi-VN') : value;
}

function reportRisks(report: GitGuardReport, repo: string, path?: string): GitGuardRisk[] {
  return report.risks.filter(
    (risk) =>
      pathKey(risk.repo) === pathKey(repo) &&
      (path === undefined || pathKey(risk.path) === pathKey(path)),
  );
}

function commandSuggestion(risk: GitGuardRisk, worktree?: GitGuardWorktree): string {
  const path = worktree?.path ?? risk.path;
  const quotedPath = `"${path.replaceAll('"', '`"')}"`;
  switch (risk.kind) {
    case 'unpushed':
      return worktree?.branch === null || worktree?.branch === undefined
        ? `git -C ${quotedPath} status -sb`
        : `git -C ${quotedPath} update-ref "refs/backup/local/${worktree.branch}" HEAD`;
    case 'stash':
      return `git -C "${risk.repo.replaceAll('"', '`"')}" stash list`;
    case 'prunable':
      return `git -C "${risk.repo.replaceAll('"', '`"')}" worktree prune`;
    case 'detached':
      return `git -C ${quotedPath} branch --contains HEAD`;
    case 'dirty':
      return `git -C ${quotedPath} status --short --ignored`;
    case 'op':
      return `git -C ${quotedPath} status`;
  }
}

function RiskRow({ risk, worktree }: { risk: GitGuardRisk; worktree?: GitGuardWorktree }) {
  const red = risk.level === 'red';
  return (
    <li className="ui-row fleet-row">
      <Chip tone={red ? 'bad' : 'warn'}>{red ? 'Đỏ' : 'Vàng'}</Chip>
      <RowWords
        name={RISK_LABELS[risk.kind]}
        meta={<span title={`${risk.detail} (${risk.path})`}>{risk.detail}</span>}
      />
      <code
        className="ui-code fleet-more py-1.5 break-all select-all"
        title="Lệnh gợi ý"
        aria-label="Lệnh gợi ý"
      >
        {commandSuggestion(risk, worktree)}
      </code>
    </li>
  );
}

function WorktreeRow({ worktree }: { worktree: GitGuardWorktree }) {
  return (
    <li className="ui-row fleet-row">
      <RowWords
        name={
          <span className="font-mono" title={worktree.path}>
            {worktree.path}
          </span>
        }
        meta={<span className="font-mono">{worktree.branch ?? 'detached'}</span>}
      />
      {worktree.unpushed > 0 && (
        <Chip tone={worktree.backedUp ? 'warn' : 'bad'}>
          {worktree.backedUp ? 'đã sao lưu' : 'chưa sao lưu'}
        </Chip>
      )}
      <p className="fleet-more text-xs text-text-muted tabular-nums">
        {worktree.unpushed} commit chưa đẩy, {worktree.dirty} tệp đổi,{' '}
        {worktree.ignored ?? 'chưa rõ'} tệp bị bỏ qua, idle {worktree.idleDays} ngày
      </p>
      {worktree.unpushedSubjects.length > 0 && (
        <ul className="fleet-more text-xs break-words text-text-secondary">
          {worktree.unpushedSubjects.map((subject, index) => (
            <li key={index}>{subject}</li>
          ))}
        </ul>
      )}
    </li>
  );
}

function MachineRisks({ source }: { source: GuardSource }) {
  const report = source.report;
  const red = report.risks.filter((risk) => risk.level === 'red').length;
  return (
    <Group
      title={source.machine === 'local' ? 'Máy local' : source.machine}
      count={report.risks.length}
      actions={
        <>
          {red > 0 && <Chip tone="bad">{red} đỏ</Chip>}
          <span className="ui-count">Quét lúc {scanTime(report.scannedAt)}</span>
        </>
      }
    >
      {report.repos.map((repo) => {
        const risks = reportRisks(report, repo.repo);
        return (
          <section key={repo.repo} className="flex min-w-0 flex-col gap-0.5" aria-label={repo.repo}>
            {risks.length > 0 && (
              <ul className="ui-list">
                {risks.map((risk) => {
                  const worktree = repo.worktrees.find(
                    (entry) => pathKey(entry.path) === pathKey(risk.path),
                  );
                  return (
                    <RiskRow
                      key={`${risk.kind}:${risk.path}`}
                      risk={risk}
                      {...(worktree === undefined ? {} : { worktree })}
                    />
                  );
                })}
              </ul>
            )}
            <details>
              <summary className="ui-row cursor-pointer">
                <span className="min-w-0 flex-1 truncate font-mono text-xs" title={repo.repo}>
                  {repo.repo}
                </span>
                <span className="ui-count">
                  {repo.worktrees.length} worktree, {risks.length} rủi ro
                </span>
              </summary>
              <ul className="ui-list pl-3">
                {repo.worktrees.map((worktree) => (
                  <WorktreeRow key={worktree.path} worktree={worktree} />
                ))}
              </ul>
            </details>
          </section>
        );
      })}
      {report.repos.length === 0 && <p className="ui-meta">Chưa tìm thấy repository.</p>}
    </Group>
  );
}

function shelfEntries(allSources: readonly GuardSource[]): ShelfEntry[] {
  return allSources.flatMap((source) =>
    source.report.repos.flatMap((repo) =>
      repo.worktrees.map((worktree) => ({
        machine: source.machine,
        repo: repo.repo,
        worktree,
        category: classifyWorktreeShelf(worktree, { ...source, repoPath: repo.repo }),
      })),
    ),
  );
}

const SHELVES: readonly { readonly category: WorktreeShelfCategory; readonly title: string }[] = [
  { category: 'doing', title: 'Đang làm' },
  { category: 'sleeping', title: 'Ngủ' },
  { category: 'trash', title: 'Rác' },
];

function WorktreeShelf({ entries }: { entries: readonly ShelfEntry[] }) {
  return (
    <details className="ui-group">
      <summary
        className="ui-group-title"
        title="Rác được tự dọn theo luật an toàn: local qua who.py prune --yes, cloud không dùng --force và giữ nhánh."
      >
        Kệ worktree <span className="ui-count">{entries.length}</span>
      </summary>
      {SHELVES.map(({ category, title }) => {
        const rows = entries.filter((entry) => entry.category === category);
        return (
          <section key={category} className="ui-section">
            <h3 className="ui-section-title">
              {title} <span className="ui-count">{rows.length}</span>
            </h3>
            {rows.length === 0 ? (
              <p className="ui-meta">Không có worktree.</p>
            ) : (
              <ul className="ui-list">
                {rows.map(({ machine, repo, worktree }) => (
                  <li key={`${machine}:${worktree.path}`} className="ui-row">
                    <RowWords
                      name={
                        <span className="font-mono" title={worktree.path}>
                          {worktree.path}
                        </span>
                      }
                      meta={
                        <span title={`${machine}, ${repo}`}>
                          {machine}, {repo}, {worktree.branch ?? 'detached'}
                        </span>
                      }
                    />
                    <span className="ui-count" title="Số ngày không hoạt động">
                      {worktree.idleDays} ngày
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </section>
        );
      })}
    </details>
  );
}

export function GuardView() {
  const fleet = useFleetState(fleetStore);
  const snapshot = fleet.snapshot;
  const allSources = snapshot === null ? [] : sources(snapshot);
  const risks = allSources.flatMap((source) => source.report.risks);
  const red = risks.filter((risk) => risk.level === 'red').length;
  const yellow = risks.filter((risk) => risk.level === 'yellow').length;
  const shelf = shelfEntries(allSources);
  const machinesWithoutGuard =
    snapshot?.machines.filter((machine) => machine.guard === undefined) ?? [];

  return (
    <Page
      title="Rủi ro mất code"
      actions={
        <>
          <span className="flex gap-1.5" aria-live="polite">
            <Chip tone={red > 0 ? 'bad' : 'plain'}>Đỏ {red}</Chip>
            <Chip tone={yellow > 0 ? 'warn' : 'plain'}>Vàng {yellow}</Chip>
          </span>
          <IconButton icon="refresh" label="Làm mới" onClick={() => fleetStore.requestFleet()} />
        </>
      }
    >
      {snapshot?.hubError && (
        <p role="alert" className="ui-note" data-tone="warn">
          Không lấy được báo cáo từ hub cloud: {snapshot.hubError} Dữ liệu máy local vẫn được hiển
          thị.
        </p>
      )}
      {snapshot === null && fleet.error !== null && (
        <p role="alert" className="ui-note" data-tone="bad">
          {fleet.error}
        </p>
      )}
      {snapshot === null && fleet.latestRequestId !== null && (
        <p role="status" className="ui-meta">
          Đang tải báo cáo git guard…
        </p>
      )}
      {snapshot !== null && allSources.length === 0 && (
        <p className="ui-meta">Chưa có máy nào gửi báo cáo git guard.</p>
      )}
      {machinesWithoutGuard.length > 0 && (
        <p className="text-xs break-words text-text-muted">
          Chưa nhận được git guard từ:{' '}
          {machinesWithoutGuard.map((machine) => machine.agentId).join(', ')}.
        </p>
      )}
      {snapshot !== null && risks.length === 0 && allSources.length > 0 && (
        <p className="ui-note" data-tone="good">
          Chưa phát hiện rủi ro mất code.
        </p>
      )}
      {snapshot !== null &&
        allSources.map((source) => <MachineRisks key={source.machine} source={source} />)}
      {snapshot !== null && <WorktreeShelf entries={shelf} />}
    </Page>
  );
}
