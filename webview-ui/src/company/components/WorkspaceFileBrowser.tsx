/**
 * WorkspaceFileBrowser: look at the workspace, without touching it.
 *
 * Everything here is a REQUEST to the server: the directory listing, the file
 * window, and any artifact the evidence points at. The browser never reads the
 * filesystem itself -- there is no filesystem in a webview, and a client-side
 * read would be both impossible and out of bounds.
 *
 * The two content kinds stay distinct on purpose. A UTF-8 page renders as text;
 * a base64 page renders as the byte count and media type the server reported,
 * because decoding an image as a string would look like corruption. Long files
 * and long artifacts are paged, and the view says when it is showing part of
 * something.
 */

import { useEffect, useMemo, useState } from 'react';

import { decodeArtifact, describeFileContent } from '../artifactView.js';
import type { CompanyClient } from '../companyClient.js';
import { COMPANY_ARTIFACT_PAGE_BYTES } from '../constants.js';
import { useCompanyState } from '../useCompanyState.js';
import { CompanyButton } from './CompanyButton.js';
import { Icon } from './Icon.js';
import { Chip, IconButton, Note, RowWords } from './ui.js';

export interface WorkspaceFileBrowserProps {
  client: CompanyClient;
  workspacePath: string;
  /** Artifact opened from an evidence link, when the user asked for one. */
  artifactId: string | null;
  onClearArtifact: () => void;
}

/** Bytes of a held artifact rendered at once; the rest is paged on demand. */
const ARTIFACT_RENDER_BYTES = COMPANY_ARTIFACT_PAGE_BYTES * 8;

function Breadcrumbs({ path, onNavigate }: { path: string; onNavigate: (next: string) => void }) {
  const crumbs = useMemo(() => {
    const parts = path === '' ? [] : path.split('/');
    return parts.map((part, index) => ({
      label: part,
      path: parts.slice(0, index + 1).join('/'),
    }));
  }, [path]);

  return (
    <nav aria-label="Đường dẫn không gian làm việc" className="flex flex-wrap items-center gap-1">
      <button
        type="button"
        className="ui-chip"
        aria-label="gốc không gian làm việc"
        title="gốc không gian làm việc"
        onClick={() => onNavigate('')}
      >
        Gốc
      </button>
      {crumbs.map((crumb) => (
        <span key={crumb.path} className="flex min-w-0 items-center gap-1">
          <span className="text-text-muted">/</span>
          <button
            type="button"
            className="ui-chip font-mono"
            onClick={() => onNavigate(crumb.path)}
          >
            {crumb.label}
          </button>
        </span>
      ))}
    </nav>
  );
}

export function WorkspaceFileBrowser({
  client,
  workspacePath,
  artifactId,
  onClearArtifact,
}: WorkspaceFileBrowserProps) {
  const state = useCompanyState(client);
  const [path, setPath] = useState('');
  const [openFile, setOpenFile] = useState<string | null>(null);

  const listing = state.fileListings[path];
  const content = openFile === null ? undefined : state.fileContents[openFile];
  const described = content?.pages[0] ? describeFileContent(content.pages[0]) : null;
  const artifact = artifactId === null ? undefined : state.artifacts[artifactId];
  const artifactText = artifact ? decodeArtifact(artifact, ARTIFACT_RENDER_BYTES) : null;

  useEffect(() => {
    client.listFiles(path);
  }, [client, path]);

  useEffect(() => {
    if (artifactId !== null) client.requestArtifact(artifactId);
  }, [client, artifactId]);

  return (
    <div className="flex h-full min-h-0 flex-col gap-2 p-2" data-testid="workspace-browser">
      <header className="flex flex-col gap-1">
        <p className="truncate font-mono text-xs text-text-muted" title={workspacePath}>
          {workspacePath || 'không có không gian làm việc'}
        </p>
        <Breadcrumbs path={path} onNavigate={setPath} />
      </header>

      {artifact && artifactText && (
        <section className="ui-section" aria-label="Tệp đính kèm">
          <div className="ui-group-head">
            <h3 className="ui-group-title text-sm">Tệp đính kèm</h3>
            <IconButton icon="close" label="Đóng" onClick={onClearArtifact} />
          </div>
          <p className="flex flex-wrap items-center gap-2 text-xs text-text-muted">
            <Chip>{artifact.contentType}</Chip>
            <span>
              đang giữ {artifact.pages.length} trang, {artifact.totalBytes} byte
              {!artifact.eof && ' (vẫn đang tải)'}
              {artifactText.clipped && ' (đang hiển thị các trang đầu)'}
            </span>
          </p>
          <pre className="ui-code max-h-64 whitespace-pre-wrap">{artifactText.text}</pre>
        </section>
      )}

      <ul className="ui-list min-h-0 flex-1 overflow-auto">
        {!listing && <li className="p-2 text-xs text-text-muted">Đang tải...</li>}
        {listing?.entries.length === 0 && (
          <li className="p-2 text-xs text-text-muted">Thư mục này trống.</li>
        )}
        {listing?.entries.map((entry) => (
          <li key={entry.path}>
            <button
              type="button"
              className="ui-row"
              data-selected={entry.path === openFile}
              onClick={() => {
                if (entry.kind === 'directory') {
                  setPath(entry.path);
                } else {
                  setOpenFile(entry.path);
                  client.readFile(entry.path);
                }
              }}
            >
              <RowWords
                lead={
                  <>
                    <Icon name={entry.kind === 'directory' ? 'folder' : 'file-text'} />
                    <span className="sr-only">
                      {entry.kind === 'directory' ? 'Thư mục' : 'Tệp'}
                    </span>
                  </>
                }
                name={entry.name}
              />
              {entry.sizeBytes !== undefined && (
                <span className="ui-count shrink-0">{entry.sizeBytes} byte</span>
              )}
            </button>
          </li>
        ))}
      </ul>

      {openFile !== null && (
        <section className="ui-section min-w-0" aria-label={`Tệp ${openFile}`}>
          <h3 className="truncate font-mono text-xs text-text" title={openFile}>
            {openFile}
          </h3>
          {!content && <p className="text-xs text-text-muted">Đang tải...</p>}
          {described?.kind === 'binary' && (
            <Note>
              Tệp nhị phân: {described.byteLength} byte
              {described.mediaType ? ` (${described.mediaType})` : ''}.
              {described.nextOffset !== null && ' Tải thêm bên dưới.'}
            </Note>
          )}
          {described?.kind === 'text' && (
            <>
              <p className="text-xs text-text-muted tabular-nums">
                đang hiển thị {described.byteLength} trong tổng số {described.totalBytes} byte
              </p>
              <pre className="ui-code max-h-64 whitespace-pre-wrap">{described.text}</pre>
            </>
          )}
          <div className="flex flex-wrap justify-end gap-2">
            {described?.nextOffset !== null && described?.nextOffset !== undefined && (
              <CompanyButton
                size="sm"
                onClick={() => client.readFile(openFile, described.nextOffset ?? 0)}
              >
                Tải thêm
              </CompanyButton>
            )}
            <CompanyButton size="sm" onClick={() => setOpenFile(null)}>
              Đóng
            </CompanyButton>
          </div>
        </section>
      )}
    </div>
  );
}
