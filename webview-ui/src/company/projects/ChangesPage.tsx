import { useEffect, useMemo, useState } from 'react';

import type { ProjectDiffFile, ProjectTreeNode } from '../../../../core/src/messages.js';
import { CompanyButton } from '../components/CompanyButton.js';
import { Chip, Choices, Empty, IconButton, Note, RowWords } from '../components/ui.js';
import { BranchComparePanel } from './BranchComparePanel.js';
import { ProjectDiffLine } from './ProjectDiffLine.js';
import { numberDiffLines } from './projectDiffLines.js';
import { type ProjectStore, useProjectState } from './projectStore.js';
import { sessionFaceHue, sessionFaceMood } from './projectTreeView.js';
import { SessionFace } from './SessionFace.js';

const VIEWS = [
  { id: 'diff', label: 'Diff' },
  { id: 'merge', label: 'Thử gộp' },
  { id: 'compare', label: 'So sánh' },
] as const;

export interface ChangesPageProps {
  store: ProjectStore;
  checkoutId: string;
  onClose: () => void;
  initialTab?: 'diff' | 'merge' | 'compare';
  initialBranchA?: string;
}

export function ChangesPage({
  store,
  checkoutId: initialCheckout,
  onClose,
  initialTab = 'diff',
  initialBranchA = '',
}: ChangesPageProps) {
  const state = useProjectState(store);
  const [tab, setTab] = useState<'diff' | 'merge' | 'compare'>(initialTab);
  const [scope, setScope] = useState<'uncommitted' | 'branch' | 'commit'>('uncommitted');
  const [sha, setSha] = useState('');
  const [selectedPath, setSelectedPath] = useState('');
  const [commentLine, setCommentLine] = useState<number | null>(null);
  const [comment, setComment] = useState('');
  const [receiver, setReceiver] = useState('');
  const [branchB, setBranchB] = useState('');
  const [picked, setPicked] = useState(initialCheckout);
  // A phone shows the file list or one file's diff, never both.
  const [reading, setReading] = useState(false);
  useEffect(() => setPicked(initialCheckout), [initialCheckout]);

  const nodes = state.nodes;
  const checkouts = nodes.filter((node) => node.kind === 'checkout' && node.path !== undefined);
  // Opened from the nav with nothing picked: start on a checkout whose lines changed, else any dirty one.
  const changed =
    checkouts.find((node) => (node.additions ?? 0) + (node.deletions ?? 0) > 0) ??
    checkouts.find((node) => node.dirty);
  const checkoutId = picked !== '' ? picked : ((changed ?? checkouts[0])?.path ?? '');

  useEffect(() => {
    store.requestTree();
  }, [store]);
  useEffect(() => {
    if (checkoutId === '' || (scope === 'commit' && !sha.trim())) return;
    store.requestDiff({ checkout: checkoutId, scope, sha: scope === 'commit' ? sha.trim() : '' });
  }, [checkoutId, scope, sha, store]);

  const checkout = nodes.find((node) => node.id === checkoutId || node.path === checkoutId);
  const repoId = checkout?.parentId;
  const branches = nodes.filter(
    (node) =>
      node.kind === 'checkout' &&
      node.parentId === repoId &&
      node.id !== checkout?.id &&
      node.branch,
  );
  const sessions = nodes.filter(
    (node) =>
      node.kind === 'session' &&
      node.parentId === checkout?.id &&
      node.sessionId &&
      !['ended', 'stopped', 'closed', 'exited'].includes((node.state ?? '').toLowerCase()),
  );
  const activeDiff =
    state.diff?.checkout === checkoutId &&
    state.diff.scope === scope &&
    (scope !== 'commit' || state.diff.sha.toLowerCase().startsWith(sha.trim().toLowerCase()))
      ? state.diff
      : null;
  const selected =
    activeDiff?.files.find((file) => file.path === selectedPath) ?? activeDiff?.files[0];
  const lines = useMemo(
    () =>
      selected?.hunks.flatMap((hunk) => numberDiffLines(`${hunk.header}\n${hunk.content}`)) ?? [],
    [selected],
  );
  const sending = Object.values(state.pending).some(
    (request) =>
      request.type === 'projectDiffRequest' &&
      request.checkout === checkoutId &&
      request.scope === scope,
  );
  const repoName = (node: ProjectTreeNode) =>
    nodes.find((candidate) => candidate.id === node.parentId)?.name ?? '';

  useEffect(() => {
    const fallback =
      sessions.find((session) => session.state === 'running')?.sessionId ??
      sessions[0]?.sessionId ??
      '';
    if (!sessions.some((session) => session.sessionId === receiver)) setReceiver(fallback);
  }, [receiver, sessions]);
  useEffect(() => {
    setSelectedPath(activeDiff?.files[0]?.path ?? '');
  }, [activeDiff]);

  const submitComment = () => {
    if (selected === undefined || commentLine === null || comment.trim() === '' || receiver === '')
      return;
    const lineIndex = lines.findIndex(
      (line) => line.newLine === commentLine || line.oldLine === commentLine,
    );
    const snippet = lines
      .slice(Math.max(0, lineIndex - 3), lineIndex + 4)
      .filter((line) => line.kind !== 'meta')
      .map((line) => `${line.newLine ?? line.oldLine ?? ''} ${line.text}`)
      .join('\n')
      .slice(0, 1200);
    store.sendComment({
      checkout: checkoutId,
      file: selected.path,
      line: commentLine,
      snippet,
      content: comment.trim().slice(0, 4000),
      receivingSessionId: receiver,
    });
    setComment('');
    setCommentLine(null);
  };

  const receiverNode = sessions.find((session) => session.sessionId === receiver);

  return (
    <main className="company-ui ui-page h-full min-h-0" aria-label="Thay đổi">
      <header className="ui-page-head">
        <h1 className="ui-title">Thay đổi</h1>
        <div className="ui-page-actions">
          <select
            aria-label="Worktree"
            className="ui-input w-auto max-w-full basis-full md:max-w-sm md:basis-auto"
            value={checkout?.path ?? ''}
            onChange={(event) => {
              setPicked(event.target.value);
              setSelectedPath('');
              setCommentLine(null);
              setReading(false);
            }}
          >
            {checkouts.length === 0 && <option value="">Đang tải worktree…</option>}
            {checkouts.map((node) => (
              <option
                key={node.id}
                value={node.path}
              >{`${node.dirty ? '● ' : ''}${repoName(node)} / ${node.branch ?? node.name}${node.dirty ? ` (+${node.additions ?? 0} −${node.deletions ?? 0})` : ''}`}</option>
            ))}
          </select>
          <nav aria-label="Chế độ xem">
            <Choices label="Chế độ xem" items={VIEWS} active={tab} onPick={setTab} />
          </nav>
          <IconButton icon="close" label="Đóng" onClick={onClose} />
        </div>
      </header>
      <div className="ui-page-body min-h-0 flex-1 gap-3! pb-3!" data-wide="true">
        {tab === 'diff' ? (
          <>
            <div className="flex flex-wrap items-center gap-2">
              <select
                aria-label="Phạm vi"
                className="ui-input w-auto max-w-full"
                value={scope}
                onChange={(event) => {
                  setScope(event.target.value as typeof scope);
                  setReading(false);
                }}
              >
                <option value="uncommitted">Chưa commit</option>
                <option value="branch">Cả nhánh so với main</option>
                <option value="commit">Theo commit</option>
              </select>
              {scope === 'commit' && (
                <input
                  aria-label="SHA commit"
                  className="ui-input w-auto min-w-48 flex-1 font-mono md:max-w-xs"
                  value={sha}
                  onChange={(event) => setSha(event.target.value)}
                  placeholder="SHA commit"
                />
              )}
              {sending && <span className="text-xs text-text-muted">Đang tải…</span>}
              {activeDiff?.truncated && (
                <Note tone="warn">Đã cắt bớt: {activeDiff.reason ?? 'diff vượt giới hạn.'}</Note>
              )}
            </div>
            <div className="flex min-h-0 flex-1 gap-3">
              <aside
                className={`ui-list min-h-0 w-full overflow-auto md:w-[min(300px,34%)] md:shrink-0 ${reading ? 'max-md:hidden' : ''}`}
                aria-label="Tệp đã thay đổi"
              >
                {activeDiff?.files.map((file) => (
                  <FileRow
                    key={file.path}
                    file={file}
                    selected={file.path === (selected?.path ?? selectedPath)}
                    onClick={() => {
                      setSelectedPath(file.path);
                      setCommentLine(null);
                      setReading(true);
                    }}
                  />
                ))}
                {activeDiff?.files.length === 0 && <Empty title="Không có thay đổi" />}
              </aside>
              <section
                className={`min-h-0 min-w-0 flex-1 overflow-auto rounded-[18px] bg-well font-mono text-xs leading-5 ${reading ? '' : 'max-md:hidden'}`}
                aria-label="Diff"
              >
                {selected === undefined ? (
                  <p className="p-4 font-sans text-text-muted">Chọn tệp để xem diff.</p>
                ) : (
                  <>
                    <div className="sticky top-0 left-0 z-10 flex min-h-11 items-center gap-2 bg-well px-3 py-1.5 font-sans text-sm">
                      <IconButton
                        className="md:hidden"
                        icon="chevron-left"
                        label="Danh sách tệp"
                        onClick={() => setReading(false)}
                      />
                      <span
                        className="min-w-0 flex-1 truncate font-mono text-xs"
                        title={selected.path}
                      >
                        {selected.oldPath ? `${selected.oldPath} → ` : ''}
                        {selected.path}
                      </span>
                      {selected.author && (
                        <span className="min-w-0 truncate text-xs text-text-muted">
                          {selected.author}
                        </span>
                      )}
                      <LineCounts file={selected} />
                    </div>
                    {selected.status === 'binary' ? (
                      <p className="p-3 font-sans text-text-muted">Tệp nhị phân</p>
                    ) : (
                      <div className="w-max min-w-full pb-2">
                        {lines.map((line, index) => (
                          <ProjectDiffLine
                            key={`${index}-${line.oldLine}-${line.newLine}`}
                            line={line}
                            filePath={selected.path}
                            onComment={setCommentLine}
                          />
                        ))}
                      </div>
                    )}
                  </>
                )}
              </section>
            </div>
            {commentLine !== null && selected && (
              <form
                className="flex flex-wrap items-end gap-2"
                onSubmit={(event) => {
                  event.preventDefault();
                  submitComment();
                }}
              >
                <label className="ui-field max-w-full">
                  Gửi tới phiên
                  <span className="flex items-center gap-2">
                    {receiverNode !== undefined && (
                      <SessionFace
                        mood={sessionFaceMood(receiverNode)}
                        hue={sessionFaceHue(receiverNode.sessionId ?? receiverNode.id)}
                      />
                    )}
                    <select
                      className="ui-input max-w-64"
                      value={receiver}
                      onChange={(event) => setReceiver(event.target.value)}
                    >
                      {sessions.map((session) => (
                        <option key={session.sessionId} value={session.sessionId}>
                          {session.title || session.sessionId}
                        </option>
                      ))}
                    </select>
                  </span>
                </label>
                <label className="ui-field min-w-[min(16rem,100%)] flex-1">
                  Nhận xét dòng {commentLine}
                  <input
                    autoFocus
                    className="ui-input"
                    value={comment}
                    maxLength={4000}
                    onChange={(event) => setComment(event.target.value)}
                  />
                </label>
                <CompanyButton
                  type="submit"
                  variant="accent"
                  disabled={!receiver || !comment.trim()}
                >
                  Gửi
                </CompanyButton>
                <CompanyButton type="button" onClick={() => setCommentLine(null)}>
                  Huỷ
                </CompanyButton>
              </form>
            )}
          </>
        ) : tab === 'merge' ? (
          <MergePanel
            store={store}
            checkout={checkout}
            branches={branches}
            branchB={branchB}
            setBranchB={setBranchB}
            nodes={nodes}
          />
        ) : (
          <BranchComparePanel
            store={store}
            checkout={checkout}
            branches={[...(checkout === undefined ? [] : [checkout]), ...branches]}
            initialBranchA={initialBranchA}
            nodes={nodes}
          />
        )}
      </div>
    </main>
  );
}

function LineCounts({ file }: { file: ProjectDiffFile }) {
  return (
    <span className="flex shrink-0 gap-1.5 text-xs tabular-nums">
      <span className="text-status-success">+{file.additions}</span>
      <span className="text-danger">−{file.deletions}</span>
    </span>
  );
}

function FileRow({
  file,
  selected,
  onClick,
}: {
  file: ProjectDiffFile;
  selected: boolean;
  onClick: () => void;
}) {
  const name = file.path.split('/').pop() ?? file.path;
  const folder = file.path.slice(0, file.path.length - name.length);
  return (
    <button
      type="button"
      onClick={onClick}
      title={file.path}
      className="ui-row shrink-0"
      data-selected={selected}
    >
      <RowWords
        name={name}
        meta={
          folder === '' && !file.author ? null : (
            <>
              {folder}
              {file.author && <span className="ml-2">{file.author}</span>}
            </>
          )
        }
      />
      <span className="ui-trail">
        {file.status !== 'modified' && <Chip>{file.status}</Chip>}
        <LineCounts file={file} />
      </span>
    </button>
  );
}

function MergePanel({
  store,
  checkout,
  branches,
  branchB,
  setBranchB,
  nodes,
}: {
  store: ProjectStore;
  checkout?: ProjectTreeNode;
  branches: ProjectTreeNode[];
  branchB: string;
  setBranchB: (branch: string) => void;
  nodes: readonly ProjectTreeNode[];
}) {
  const [branchA, setBranchA] = useState(checkout?.branch ?? '');
  const [requestId, setRequestId] = useState<string | null>(null);
  useEffect(() => setBranchA(checkout?.branch ?? ''), [checkout?.branch]);
  // A result belongs to the pair it was asked for; another pair starts blank.
  useEffect(() => setRequestId(null), [branchA, branchB]);
  const state = useProjectState(store);
  // Matched by request id: the server may spell the repo path differently from the tree.
  const answer = requestId === null ? undefined : state.results[requestId];
  const result = answer?.type === 'projectMergePreviewResult' ? answer : undefined;
  const running = requestId !== null && state.pending[requestId] !== undefined;
  const repo = nodes.find((node) => node.id === checkout?.parentId);
  const failed =
    result !== undefined &&
    result.reason !== undefined &&
    result.reason !== '' &&
    result.conflicts.length === 0 &&
    !result.clean;
  return (
    <section className="ui-group min-h-0 overflow-auto">
      <div className="flex flex-wrap items-end gap-2">
        <label className="ui-field max-w-full">
          Nhánh hiện tại
          <select
            className="ui-input font-mono"
            value={branchA}
            onChange={(event) => setBranchA(event.target.value)}
          >
            <option value="">Chọn nhánh</option>
            {[checkout, ...branches]
              .filter((node): node is ProjectTreeNode => node !== undefined && Boolean(node.branch))
              .map((node) => (
                <option key={node.id} value={node.branch ?? ''}>
                  {node.branch}
                </option>
              ))}
          </select>
        </label>
        <span aria-hidden="true" className="flex min-h-9 items-center text-text-muted">
          →
        </span>
        <label className="ui-field max-w-full">
          Nhánh kia
          <select
            className="ui-input font-mono"
            value={branchB}
            onChange={(event) => setBranchB(event.target.value)}
          >
            <option value="">Chọn nhánh</option>
            {branches.map((node) => (
              <option key={node.id} value={node.branch ?? ''}>
                {node.branch}
              </option>
            ))}
          </select>
        </label>
        <CompanyButton
          variant="accent"
          disabled={running || !repo?.path || !branchA || !branchB || branchA === branchB}
          onClick={() => {
            if (repo?.path) setRequestId(store.previewMerge({ repo: repo.path, branchA, branchB }));
          }}
        >
          {running ? 'Đang thử…' : 'Thử gộp'}
        </CompanyButton>
        <span className="flex min-h-9 items-center">
          <Chip title="Chỉ xét phần đã commit; thay đổi chưa commit không được tính.">
            Chỉ phần đã commit
          </Chip>
        </span>
      </div>
      {result !== undefined && (
        <div role="status" className="ui-note" data-tone={result.clean ? 'good' : 'bad'}>
          <p className="w-full">
            {failed
              ? result.reason
              : result.clean
                ? 'Không có xung đột'
                : `Có xung đột ở ${result.conflicts.length} tệp`}
          </p>
          {result.conflicts.map((file) => (
            <p key={file} className="w-full font-mono text-text">
              {file}
            </p>
          ))}
        </div>
      )}
    </section>
  );
}
