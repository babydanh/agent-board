import type {
  LedgerOpenSpecChange,
  LedgerOpenSpecFileName,
} from '../../../../core/src/messages.js';
import type { LedgerOpenSpecFileView } from '../ledger/ledgerStore.js';
import { CompanyButton } from './CompanyButton.js';
import { Chip, Empty, IconButton, Meter, Note } from './ui.js';

export interface OpenSpecPageProps {
  readonly changes: readonly LedgerOpenSpecChange[] | null;
  readonly loading: boolean;
  readonly error: string | null;
  readonly file: LedgerOpenSpecFileView | null;
  readonly onRefresh: () => void;
  readonly onOpenFile: (change: LedgerOpenSpecChange, file: LedgerOpenSpecFileName) => void;
  readonly onCloseFile: () => void;
}

const OPEN_SPEC_FILES: readonly {
  readonly file: LedgerOpenSpecFileName;
  readonly label: string;
}[] = [
  { file: 'proposal.md', label: 'Mở proposal' },
  { file: 'tasks.md', label: 'Mở tasks' },
  { file: 'handoff.md', label: 'Mở handoff' },
];

function hasOpenSpecFile(change: LedgerOpenSpecChange, file: LedgerOpenSpecFileName): boolean {
  switch (file) {
    case 'proposal.md':
      return change.hasProposal;
    case 'tasks.md':
      return change.hasTasks;
    case 'handoff.md':
      return change.hasHandoff;
  }
}

export function OpenSpecPage({
  changes,
  loading,
  error,
  file,
  onRefresh,
  onOpenFile,
  onCloseFile,
}: OpenSpecPageProps) {
  return (
    <main className="company-shell-page ui-page" aria-label="OpenSpec">
      <header className="ui-page-head">
        <h1 className="ui-title" title="Changes và tiến độ theo từng repo, worktree, nhánh.">
          OpenSpec
        </h1>
        {changes !== null && <span className="ui-count">{changes.length}</span>}
        <div className="ui-page-actions">
          <CompanyButton onClick={onRefresh} disabled={loading}>
            {loading ? 'Đang làm mới…' : 'Làm mới'}
          </CompanyButton>
        </div>
      </header>
      <div className="ui-page-body">
        {error !== null && <Note tone="bad">{error}</Note>}
        {loading && changes === null && <Note>Đang đọc OpenSpec của các worktree…</Note>}
        {error === null && !loading && (changes === null || changes.length === 0) && (
          <Empty title="Không tìm thấy OpenSpec changes" />
        )}
        {changes !== null && changes.length > 0 && (
          <ul aria-label="Danh sách OpenSpec changes" className="flex flex-col gap-3">
            {changes.map((change) => (
              <li key={`${change.worktree}/${change.id}`} className="ui-group">
                <div className="ui-group-head flex-wrap">
                  <h2 className="ui-group-title break-all">{change.id}</h2>
                  {change.totalTasks > 0 && (
                    <span className="ui-count" title="Tasks đã xong">
                      {change.completedTasks}/{change.totalTasks} tasks
                    </span>
                  )}
                  <Chip>
                    {change.progressPercent === null
                      ? 'Chưa rõ tiến độ'
                      : `Tiến độ ${change.progressPercent}%`}
                  </Chip>
                </div>
                {change.progressPercent !== null && (
                  <div className="flex">
                    <Meter
                      label={`Tiến độ ${change.id}`}
                      share={change.progressPercent / 100}
                      {...(change.progressPercent >= 100 ? { tone: 'good' as const } : {})}
                    />
                  </div>
                )}
                <p className="text-xs leading-relaxed text-text-secondary">{change.summary}</p>
                <div className="flex flex-wrap items-center gap-2" title={change.worktree}>
                  <Chip>{change.repoName}</Chip>
                  <Chip>{change.worktreeName}</Chip>
                  <Chip>
                    <span className="font-mono">{change.branch ?? 'Chưa rõ nhánh'}</span>
                  </Chip>
                  <span className="min-w-0 flex-1 basis-40 truncate font-mono text-xs text-text-muted">
                    {change.worktree}
                  </span>
                </div>
                <div className="flex flex-wrap gap-2">
                  {OPEN_SPEC_FILES.filter(({ file: fileName }) =>
                    hasOpenSpecFile(change, fileName),
                  ).map(({ file: fileName, label }) => (
                    <CompanyButton
                      key={fileName}
                      size="sm"
                      onClick={() => onOpenFile(change, fileName)}
                    >
                      {label}
                    </CompanyButton>
                  ))}
                </div>
              </li>
            ))}
          </ul>
        )}
        {file !== null && (
          <section aria-label={`Tệp ${file.changeId}/${file.file}`} className="ui-group">
            <header className="ui-group-head">
              <h2
                className="min-w-0 flex-1 truncate font-mono text-xs text-text"
                title={`${file.worktree}/openspec/changes/${file.changeId}/${file.file}`}
              >
                {file.changeId}/{file.file}
              </h2>
              <IconButton icon="close" label="Đóng" onClick={onCloseFile} />
            </header>
            {file.status === 'loading' && <p className="text-xs text-text-muted">Đang mở tệp…</p>}
            {file.status === 'failed' && (
              <Note tone="bad">{file.reason ?? 'Không đọc được tệp OpenSpec.'}</Note>
            )}
            {file.status === 'done' && (
              <pre className="ui-code max-h-[55vh] break-words whitespace-pre-wrap">
                {file.content}
              </pre>
            )}
          </section>
        )}
      </div>
    </main>
  );
}
