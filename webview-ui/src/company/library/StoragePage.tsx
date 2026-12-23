import { useEffect, useMemo, useState } from 'react';

import type { LibraryStorageResult } from '../../../../core/src/messages.js';
import { serverToken } from '../../transport/serverToken.js';
import { AgentFace } from '../components/AgentFace.js';
import { CompanyButton } from '../components/CompanyButton.js';
import { Chip, Choices, Empty, Group, Note, Page, RowWords, SearchBox } from '../components/ui.js';
import { libraryStore } from './libraryClient.js';
import type { LibraryStorageKind } from './libraryStore.js';
import { useLibraryState } from './libraryStore.js';

const TABS: ReadonlyArray<{ id: LibraryStorageKind; label: string }> = [
  { id: 'workItems', label: 'Việc cũ' },
  { id: 'sessions', label: 'Phiên' },
  { id: 'openViking', label: 'OpenViking' },
  { id: 'proofs', label: 'Proof' },
];
const AGENT_TYPES = [
  { id: '', label: 'Mọi loại' },
  { id: 'main', label: 'Main' },
  { id: 'sub', label: 'Sub' },
  { id: 'claude', label: 'Claude' },
  { id: 'agy', label: 'agy' },
] as const;

export function StoragePage() {
  const [kind, setKind] = useState<LibraryStorageKind>('workItems');
  const [query, setQuery] = useState('');
  const [repo, setRepo] = useState('');
  const [agentType, setAgentType] = useState('');
  const [from, setFrom] = useState('');
  const [to, setTo] = useState('');
  const [restoreId, setRestoreId] = useState('');
  const [restoreRequestId, setRestoreRequestId] = useState('');
  const [restoreError, setRestoreError] = useState('');
  const library = useLibraryState(libraryStore);
  const result = library.storage[kind];
  const restoreResult =
    restoreRequestId === '' ? undefined : library.commandResults[restoreRequestId];

  useEffect(() => {
    const timer = window.setTimeout(() => {
      libraryStore.searchStorage(kind, {
        query: query.slice(0, 200),
        ...(repo === '' ? {} : { repo }),
        ...(agentType === '' ? {} : { agentType: agentType as 'main' | 'sub' | 'claude' | 'agy' }),
        ...(from === '' ? {} : { from }),
        ...(to === '' ? {} : { to }),
      });
    }, 180);
    return () => window.clearTimeout(timer);
  }, [kind, query, repo, agentType, from, to]);

  useEffect(() => {
    if (restoreResult === undefined) return;
    setRestoreId('');
    setRestoreRequestId('');
    if (restoreResult.ok) {
      setRestoreError('');
      libraryStore.searchStorage('workItems', { query });
    } else {
      setRestoreError(restoreResult.reason ?? 'Không thể khôi phục việc.');
    }
  }, [query, restoreResult]);

  const loading = Object.values(library.pending).some(
    (request) => request.type === 'libraryStorageSearchRequest' && request.kind === kind,
  );
  const error = library.errors.storage;
  const visibleResults = useMemo(() => result?.results ?? [], [result]);
  function restore(itemId: string): void {
    setRestoreId(itemId);
    setRestoreError('');
    setRestoreRequestId(libraryStore.restoreWorkItem(itemId));
  }

  const searchLabel = kind === 'openViking' ? 'Tìm trong OpenViking' : 'Tìm trong lưu trữ';
  const hasProofs = kind === 'proofs' && visibleResults.some((entry) => entry.proofUrl);

  return (
    <Page
      title="Lưu trữ"
      actions={<SearchBox label={searchLabel} value={query} onValue={setQuery} />}
    >
      <Choices label="Bộ lọc" items={TABS} active={kind} onPick={setKind} />
      {kind === 'workItems' && (
        <div className="grid max-w-sm gap-2">
          <label className="ui-field">
            Repo
            <input
              placeholder="Đường dẫn repo"
              value={repo}
              onChange={(event) => setRepo(event.target.value)}
              className="ui-input"
            />
          </label>
        </div>
      )}
      {kind === 'sessions' && (
        <div className="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-4">
          <label className="ui-field">
            Loại agent
            <select
              value={agentType}
              onChange={(event) => setAgentType(event.target.value)}
              className="ui-input"
            >
              {AGENT_TYPES.map((type) => (
                <option key={type.id} value={type.id}>
                  {type.label}
                </option>
              ))}
            </select>
          </label>
          <label className="ui-field">
            Repo
            <input
              placeholder="Đường dẫn repo"
              value={repo}
              onChange={(event) => setRepo(event.target.value)}
              className="ui-input"
            />
          </label>
          <label className="ui-field">
            Từ ngày
            <input
              type="date"
              value={from}
              onChange={(event) => setFrom(event.target.value)}
              className="ui-input"
            />
          </label>
          <label className="ui-field">
            Đến ngày
            <input
              type="date"
              value={to}
              onChange={(event) => setTo(event.target.value)}
              className="ui-input"
            />
          </label>
        </div>
      )}
      {error && <Note tone="bad">{error}</Note>}
      {restoreError && <Note tone="bad">{restoreError}</Note>}
      {loading && visibleResults.length === 0 ? <Note>Đang tìm trong lưu trữ…</Note> : null}
      {!loading && visibleResults.length === 0 && !error ? (
        <Empty title="Chưa có mục phù hợp" hint="Đổi từ khóa hoặc bộ lọc." />
      ) : null}
      {hasProofs && (
        <div className="grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-3">
          {visibleResults.map(
            (entry) => entry.proofUrl && <ProofCard key={entry.id} proof={entry} />,
          )}
        </div>
      )}
      {!hasProofs && visibleResults.length > 0 && (
        <Group label="Kết quả">
          <ul className="ui-list">
            {visibleResults.map((entry) => (
              <StorageRow
                key={entry.id}
                entry={entry}
                {...(kind === 'workItems'
                  ? { restoring: restoreId === entry.id, onRestore: () => restore(entry.id) }
                  : {})}
              />
            ))}
          </ul>
        </Group>
      )}
    </Page>
  );
}

function StorageRow({
  entry,
  restoring = false,
  onRestore,
}: {
  entry: LibraryStorageResult;
  restoring?: boolean;
  onRestore?: () => void;
}) {
  const meta = [entry.description, entry.repo, entry.assignee, entry.uri, storageDetail(entry)]
    .filter(Boolean)
    .join(', ');
  return (
    <li className="ui-row flex-wrap [&>.ui-words]:basis-48">
      <RowWords
        {...(entry.assignee ? { lead: <AgentFace id={entry.assignee} tone="parked" /> } : {})}
        name={<span title={entry.title}>{entry.title}</span>}
        meta={meta && <span className="break-all whitespace-normal">{meta}</span>}
      />
      <span className="ui-trail max-w-full flex-wrap">
        {entry.status && <Chip>{entry.status}</Chip>}
        {onRestore && (
          <CompanyButton type="button" size="sm" disabled={restoring} onClick={onRestore}>
            {restoring ? 'Đang khôi phục…' : 'Khôi phục'}
          </CompanyButton>
        )}
      </span>
    </li>
  );
}

function storageDetail(entry: LibraryStorageResult): string {
  const details = [
    entry.cwd,
    entry.timestamp ? formatDate(entry.timestamp) : undefined,
    entry.editedFileCount === undefined ? undefined : `${entry.editedFileCount} tệp đã sửa`,
    entry.transcriptPath,
    entry.score === undefined ? undefined : `Điểm ${entry.score}`,
  ];
  return details.filter(Boolean).join(', ');
}

function formatDate(value: string): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : date.toLocaleString('vi-VN');
}

function ProofCard({ proof }: { proof: LibraryStorageResult }) {
  const [objectUrl, setObjectUrl] = useState<string | null>(null);
  const isImage = proof.mediaType?.startsWith('image/') ?? false;
  const isVideo = proof.mediaType?.startsWith('video/') ?? false;

  useEffect(() => {
    if ((!isImage && !isVideo) || !proof.proofUrl) return;
    let disposed = false;
    let createdUrl: string | null = null;
    const headers = serverToken === null ? undefined : { Authorization: `Bearer ${serverToken}` };
    void fetch(proof.proofUrl, { headers })
      .then((response) => {
        if (!response.ok) throw new Error('Tải minh chứng thất bại');
        return response.blob();
      })
      .then((blob) => {
        if (disposed) return;
        createdUrl = URL.createObjectURL(blob);
        setObjectUrl(createdUrl);
      })
      .catch(() => setObjectUrl(null));
    return () => {
      disposed = true;
      if (createdUrl) URL.revokeObjectURL(createdUrl);
    };
  }, [isImage, isVideo, proof.proofUrl]);

  async function download(): Promise<void> {
    if (!proof.proofUrl) return;
    const headers = serverToken === null ? undefined : { Authorization: `Bearer ${serverToken}` };
    const response = await fetch(proof.proofUrl, { headers });
    if (!response.ok) return;
    const url = URL.createObjectURL(await response.blob());
    const link = document.createElement('a');
    link.href = url;
    link.download = proof.title;
    link.click();
    URL.revokeObjectURL(url);
  }

  return (
    <article className="ui-group overflow-hidden">
      <h3 className="ui-name" title={proof.title}>
        {proof.title}
      </h3>
      {isImage && objectUrl && (
        <img
          src={objectUrl}
          alt={proof.title}
          className="max-h-80 w-full rounded-xl object-contain"
        />
      )}
      {isVideo && objectUrl && (
        <video src={objectUrl} controls className="max-h-80 w-full rounded-xl" />
      )}
      {(isImage || isVideo) && !objectUrl && <Note>Đang tải xem trước…</Note>}
      <p className="ui-meta break-all whitespace-normal">
        {proof.timestamp ? formatDate(proof.timestamp) : proof.description}
      </p>
      <CompanyButton type="button" className="self-start" onClick={() => void download()}>
        {isImage || isVideo ? 'Tải xuống' : 'Mở / tải xuống'}
      </CompanyButton>
    </article>
  );
}
