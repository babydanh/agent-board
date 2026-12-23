import { useEffect, useState } from 'react';

import type {
  ProjectBranchCompareMessage,
  ProjectDiffMessage,
  ProjectTreeNode,
} from '../../../../core/src/messages.js';
import { relativeTimeVi } from '../agentSidebarView.js';
import { CompanyButton } from '../components/CompanyButton.js';
import { Chip, Empty, Group, Note, RowWords } from '../components/ui.js';
import { ledgerStore } from '../ledger/ledgerClient.js';
import { useNow } from '../useNow.js';
import {
  chooseMergeFirst,
  chooseNewerSide,
  classifyComparedFiles,
  composeRebaseMessage,
} from './branchCompareView.js';
import { ProjectDiffLine } from './ProjectDiffLine.js';
import { numberDiffLines } from './projectDiffLines.js';
import { type ProjectStore, useProjectState } from './projectStore.js';
import { sessionFaceHue, sessionFaceMood } from './projectTreeView.js';
import { SessionFace } from './SessionFace.js';

interface BranchComparePanelProps {
  store: ProjectStore;
  checkout?: ProjectTreeNode;
  branches: ProjectTreeNode[];
  initialBranchA: string;
  nodes: readonly ProjectTreeNode[];
}

export function BranchComparePanel({
  store,
  checkout,
  branches,
  initialBranchA,
  nodes,
}: BranchComparePanelProps) {
  const state = useProjectState(store);
  const [branchA, setBranchA] = useState(initialBranchA || checkout?.branch || '');
  const [branchB, setBranchB] = useState('');
  const [requestId, setRequestId] = useState<string | null>(null);
  const [expandedConflict, setExpandedConflict] = useState<string | null>(null);
  const [diffVisible, setDiffVisible] = useState(false);
  const repo = nodes.find((node) => node.id === checkout?.parentId);
  const resultValue = requestId === null ? undefined : state.results[requestId];
  const result = resultValue?.type === 'projectBranchCompare' ? resultValue : undefined;
  const pending = requestId !== null && state.pending[requestId] !== undefined;
  const failure =
    requestId === null
      ? undefined
      : state.errors[`compare:${repo?.path ?? ''}:${branchA}:${branchB}`];

  useEffect(
    () => setBranchA(initialBranchA || checkout?.branch || ''),
    [initialBranchA, checkout?.branch],
  );
  useEffect(() => setRequestId(null), [branchA, branchB]);
  const compare = () => {
    if (!repo?.path || !branchA || !branchB || branchA === branchB) return;
    setRequestId(store.requestBranchCompare({ repo: repo.path, branchA, branchB }));
    setDiffVisible(false);
  };
  const startDiff = () => {
    if (result?.a.checkout === undefined) return;
    store.requestDiff({ checkout: result.a.checkout, scope: 'compare', sha: result.branchB });
    setDiffVisible(true);
  };
  const diff =
    state.diff?.scope === 'compare' && state.diff.checkout === result?.a.checkout
      ? state.diff
      : null;

  return (
    <section
      className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto"
      aria-label="So sánh nhánh"
    >
      <div className="flex flex-wrap items-end gap-2">
        <label className="ui-field max-w-full">
          Nhánh A
          <select
            aria-label="Nhánh A"
            className="ui-input font-mono"
            value={branchA}
            onChange={(event) => setBranchA(event.target.value)}
          >
            <option value="">Chọn nhánh</option>
            {branches
              .filter((node) => node.branch)
              .map((node) => (
                <option key={node.id} value={node.branch}>
                  {node.branch}
                </option>
              ))}
          </select>
        </label>
        <button
          type="button"
          aria-label="Đổi chỗ hai nhánh"
          title="Đổi chỗ hai nhánh"
          className="ui-icon"
          onClick={() => {
            setBranchA(branchB);
            setBranchB(branchA);
          }}
        >
          ⇄
        </button>
        <label className="ui-field max-w-full">
          Nhánh B
          <select
            aria-label="Nhánh B"
            className="ui-input font-mono"
            value={branchB}
            onChange={(event) => setBranchB(event.target.value)}
          >
            <option value="">Chọn nhánh</option>
            {branches
              .filter((node) => node.branch)
              .map((node) => (
                <option key={node.id} value={node.branch}>
                  {node.branch}
                </option>
              ))}
          </select>
        </label>
        <CompanyButton
          variant="accent"
          disabled={pending || !repo?.path || !branchA || !branchB || branchA === branchB}
          onClick={compare}
        >
          {pending ? 'Đang so sánh…' : 'So sánh'}
        </CompanyButton>
      </div>
      {!result && !pending && !failure && <Empty title="Chọn hai nhánh để so sánh" />}
      {failure && <Note tone="bad">{failure}</Note>}
      {result?.reason && <Note tone="bad">{result.reason}</Note>}
      {result && !result.reason && (
        <CompareResult
          result={result}
          store={store}
          nodes={nodes}
          expandedConflict={expandedConflict}
          setExpandedConflict={setExpandedConflict}
          onDiff={startDiff}
        />
      )}
      {diffVisible && <DiffResult diff={diff} />}
    </section>
  );
}

function CompareResult({
  result,
  store,
  nodes,
  expandedConflict,
  setExpandedConflict,
  onDiff,
}: {
  result: ProjectBranchCompareMessage;
  store: ProjectStore;
  nodes: readonly ProjectTreeNode[];
  expandedConflict: string | null;
  setExpandedConflict: (file: string | null) => void;
  onDiff: () => void;
}) {
  const state = useProjectState(store);
  const [commitCheckout, setCommitCheckout] = useState<string | null>(null);
  const newer = chooseNewerSide(result.a, result.b);
  const files = classifyComparedFiles(result.files);
  const mergeFirst = chooseMergeFirst(
    result.onlyA.length,
    result.onlyB.length,
    result.branchA,
    result.branchB,
  );
  const rebaseBranch = mergeFirst === result.branchA ? result.branchB : result.branchA;
  const rebaseSide = rebaseBranch === result.branchA ? result.a : result.b;
  const sessions =
    rebaseSide.checkout === undefined
      ? []
      : nodes.filter(
          (node) =>
            node.kind === 'session' &&
            node.parentId ===
              nodes.find((candidate) => candidate.path === rebaseSide.checkout)?.id &&
            node.sessionId &&
            !['ended', 'stopped', 'closed', 'exited'].includes((node.state ?? '').toLowerCase()),
        );
  const message = composeRebaseMessage({
    file: result.conflicts[0]?.file ?? '(các tệp xung đột)',
    line: result.conflicts[0]?.hunks[0]?.line ?? 1,
    checkout: rebaseSide.checkout ?? '',
    branch: mergeFirst,
  });
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    await navigator.clipboard.writeText(message.slice(message.indexOf('git -C')));
    setCopied(true);
  };

  function openCommit(sha: string, branch: string): void {
    const side = branch === result.branchA ? result.a : result.b;
    if (side.checkout) {
      store.requestDiff({ checkout: side.checkout, scope: 'commit', sha });
      setCommitCheckout(side.checkout);
    }
  }
  const commitDiff =
    state.diff?.scope === 'commit' && state.diff.checkout === commitCheckout ? state.diff : null;
  return (
    <div className="flex flex-col gap-3 text-sm">
      <div className="grid gap-3 md:grid-cols-2">
        <SideSummary label="A" side={result.a} newer={newer === 'a'} />
        <SideSummary label="B" side={result.b} newer={newer === 'b'} />
      </div>
      <div className="grid gap-3 md:grid-cols-2">
        <CommitList
          label="Chỉ có ở A"
          commits={result.onlyA}
          branch={result.branchA}
          onOpen={openCommit}
        />
        <CommitList
          label="Chỉ có ở B"
          commits={result.onlyB}
          branch={result.branchB}
          onOpen={openCommit}
        />
      </div>
      <div className="grid gap-3 md:grid-cols-2">
        <DirtyFiles branch={result.branchA} side={result.a} />
        <DirtyFiles branch={result.branchB} side={result.b} />
      </div>
      <details className="ui-group">
        <summary className="ui-group-title min-h-7">
          File cả hai cùng sửa ({files.both.length})
        </summary>
        <ul className="mt-2 flex flex-col gap-1">
          {files.both.map((file) => {
            const clash = result.files.find((item) => item.path === file)?.conflict;
            return (
              <li key={file} className="flex min-w-0 items-center gap-2">
                <Chip tone={clash ? 'bad' : 'good'}>{clash ? 'đụng' : 'tự gộp'}</Chip>
                <span className="min-w-0 font-mono text-xs break-all">{file}</span>
              </li>
            );
          })}
        </ul>
        <p className="mt-2 text-xs break-words text-text-muted">
          Chỉ A: {files.onlyA.join(', ') || 'không có'}
        </p>
        <p className="text-xs break-words text-text-muted">
          Chỉ B: {files.onlyB.join(', ') || 'không có'}
        </p>
      </details>
      <section className="ui-group" aria-label="Gộp thử">
        <h3
          className={`ui-group-title ${result.mergeClean ? 'text-status-success' : 'text-danger'}`}
        >
          {result.mergeClean ? 'Gộp thử sạch' : `Gộp thử: đụng ${result.conflicts.length} tệp`}
        </h3>
        {!result.mergeClean &&
          result.conflicts.map((conflict) => (
            <div key={conflict.file} className="min-w-0">
              <button
                type="button"
                className="ui-row font-mono text-xs"
                aria-expanded={expandedConflict === conflict.file}
                onClick={() =>
                  setExpandedConflict(expandedConflict === conflict.file ? null : conflict.file)
                }
              >
                <span className="min-w-0 flex-1 break-all">{conflict.file}</span>
                <span aria-hidden="true">{expandedConflict === conflict.file ? '⌄' : '›'}</span>
              </button>
              {expandedConflict === conflict.file &&
                conflict.hunks.map((hunk, index) => (
                  <div key={`${hunk.line}-${index}`} className="mt-2">
                    <p className="text-xs text-text-muted">Dòng {hunk.line}</p>
                    <div className="grid gap-2 md:grid-cols-2">
                      <pre className="ui-code bg-status-success/10!">A: {hunk.ours}</pre>
                      <pre className="ui-code bg-danger/10!">B: {hunk.theirs}</pre>
                    </div>
                  </div>
                ))}
            </div>
          ))}
        <Note>
          Gộp trước {mergeFirst}, sau đó rebase {rebaseBranch}, giữ ý hai bên, chạy test rồi
          merge-lane.
        </Note>
        {result.conflicts.length > 0 && (
          <div className="flex flex-wrap gap-2">
            {sessions.length > 0 ? (
              sessions.map((session) => (
                <CompanyButton
                  key={session.sessionId}
                  className="max-w-full"
                  onClick={() => {
                    if (session.sessionId) ledgerStore.sendMessage(session.sessionId, message);
                  }}
                >
                  <SessionFace
                    mood={sessionFaceMood(session)}
                    hue={sessionFaceHue(session.sessionId ?? session.id)}
                    size="sm"
                  />
                  <span className="min-w-0 truncate">
                    Giao agent {session.title || session.sessionId}
                  </span>
                </CompanyButton>
              ))
            ) : (
              <CompanyButton onClick={() => void copy()}>
                {copied ? 'Đã chép lệnh' : 'Chép lệnh'}
              </CompanyButton>
            )}
          </div>
        )}
      </section>
      <section className="ui-group" aria-label="Diff A và B">
        <div className="ui-group-head">
          <h3 className="ui-group-title">Diff A ⇄ B</h3>
          <CompanyButton size="sm" onClick={onDiff}>
            Xem diff
          </CompanyButton>
        </div>
      </section>
      {commitCheckout !== null && <DiffResult diff={commitDiff} />}
    </div>
  );
}

function SideSummary({
  label,
  side,
  newer,
}: {
  label: string;
  side: ProjectBranchCompareMessage['a'];
  newer: boolean;
}) {
  const now = useNow();
  const age = side.lastCommitAt === null ? null : relativeTimeVi(side.lastCommitAt, now);
  return (
    <Group
      title={
        <>
          {label} <span className="font-mono text-sm">{side.branch}</span>
        </>
      }
      actions={newer ? <Chip tone="accent">★ mới hơn</Chip> : undefined}
    >
      {side.lastCommitSubject && <p className="text-sm break-words">{side.lastCommitSubject}</p>}
      <p className="flex gap-2 text-xs text-text-muted">
        <code>{side.head.slice(0, 8)}</code>
        <span>{age ?? 'Chưa có commit'}</span>
      </p>
    </Group>
  );
}

function CommitList({
  label,
  commits,
  branch,
  onOpen,
}: {
  label: string;
  commits: ProjectBranchCompareMessage['onlyA'];
  branch: string;
  onOpen: (sha: string, branch: string) => void;
}) {
  const now = useNow();
  return (
    <Group title={label} count={commits.length}>
      {commits.length === 0 ? (
        <p className="text-xs text-text-muted">Không có commit riêng.</p>
      ) : (
        <ul className="ui-list">
          {commits.map((commit) => (
            <li key={commit.sha}>
              <button
                type="button"
                className="ui-row"
                title={commit.subject}
                onClick={() => onOpen(commit.sha, branch)}
              >
                <RowWords
                  name={commit.subject}
                  meta={
                    <>
                      <code>{commit.sha.slice(0, 8)}</code>
                      <span className="mx-2">{commit.author}</span>
                      {relativeTimeVi(commit.at, now) ?? commit.at}
                    </>
                  }
                />
              </button>
            </li>
          ))}
        </ul>
      )}
    </Group>
  );
}

function DirtyFiles({ branch, side }: { branch: string; side: ProjectBranchCompareMessage['a'] }) {
  return (
    <Group
      title={
        <>
          Chưa commit <span className="font-mono text-sm">{branch}</span>
        </>
      }
    >
      {side.checkout === undefined ? (
        <p className="text-xs text-text-muted">Không có worktree.</p>
      ) : side.dirtyFiles.length === 0 ? (
        <p className="text-xs text-text-muted">Sạch.</p>
      ) : (
        <ul className="flex flex-col gap-1">
          {side.dirtyFiles.map((file) => (
            <li key={file.path} className="flex min-w-0 items-center gap-2">
              <Chip>{file.status}</Chip>
              <span className="min-w-0 font-mono text-xs break-all">{file.path}</span>
            </li>
          ))}
        </ul>
      )}
    </Group>
  );
}

function DiffResult({ diff }: { diff: ProjectDiffMessage | null }) {
  if (diff === null)
    return (
      <p role="status" className="text-xs text-text-muted">
        Đang tải diff…
      </p>
    );
  return (
    <section className="flex flex-col gap-2" aria-label="Diff nhánh A với B">
      {diff.files.length === 0 ? (
        <p className="text-sm text-text-muted">Không có khác biệt.</p>
      ) : (
        diff.files.map((file) => {
          const lines = numberDiffLines(
            file.hunks.map((hunk) => `${hunk.header}\n${hunk.content}`).join('\n'),
          );
          return (
            <details key={file.path} className="rounded-xl bg-panel px-3 py-2">
              <summary className="min-h-7 cursor-pointer content-center font-mono text-xs break-all">
                {file.path}
              </summary>
              <div className="mt-2 overflow-auto rounded-xl bg-well py-1 font-mono text-xs leading-5">
                <div className="w-max min-w-full">
                  {lines.map((line, index) => (
                    <ProjectDiffLine
                      key={`${index}-${line.oldLine}-${line.newLine}`}
                      line={line}
                      filePath={file.path}
                    />
                  ))}
                </div>
              </div>
            </details>
          );
        })
      )}
    </section>
  );
}
