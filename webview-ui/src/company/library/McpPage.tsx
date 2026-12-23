import { useEffect, useState } from 'react';

import type { LibraryMcpServer } from '../../../../core/src/messages.js';
import {
  Chip,
  Choices,
  Empty,
  Group,
  IconButton,
  Note,
  Page,
  RowWords,
  SearchBox,
  type Tone,
} from '../components/ui.js';
import { libraryStore } from './libraryClient.js';
import { useLibraryState } from './libraryStore.js';

const TOOL_LABELS: Record<LibraryMcpServer['tools'][number], string> = {
  omp: 'omp',
  claude: 'Claude',
  agy: 'agy',
};

const STATUS_LABELS: Record<LibraryMcpServer['status'], string> = {
  connected: 'Đã kết nối',
  error: 'Lỗi kết nối',
  unchecked: 'Chưa kiểm tra',
};

const STATUS_TONES: Record<LibraryMcpServer['status'], Tone> = {
  connected: 'good',
  error: 'bad',
  unchecked: 'plain',
};

const TOOL_FILTERS = [
  { id: 'all', label: 'Tất cả công cụ' },
  { id: 'omp', label: 'omp' },
  { id: 'claude', label: 'Claude' },
  { id: 'agy', label: 'agy' },
];

const TRANSPORT_LABELS: Record<LibraryMcpServer['transport'], string> = {
  stdio: 'Lệnh cục bộ',
  http: 'HTTP',
  sse: 'SSE',
};

export function McpPage() {
  const state = useLibraryState(libraryStore);
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState('all');
  const [checkingRequestId, setCheckingRequestId] = useState<string>();
  const [checkingName, setCheckingName] = useState<string>();

  useEffect(() => {
    libraryStore.requestSnapshot('mcp');
  }, []);

  const snapshot = state.mcp;
  const isLoading =
    snapshot === null &&
    Object.values(state.pending).some(
      (request) => request.type === 'librarySnapshotRequest' && request.section === 'mcp',
    );
  const servers = (snapshot?.servers ?? []).filter((server) => {
    const matchesTool =
      filter === 'all' || server.tools.includes(filter as LibraryMcpServer['tools'][number]);
    const search =
      `${server.name} ${server.commandName ?? ''} ${server.endpoint ?? ''}`.toLocaleLowerCase();
    return matchesTool && search.includes(query.trim().toLocaleLowerCase());
  });
  const commandResult = checkingRequestId ? state.commandResults[checkingRequestId] : undefined;
  const isChecking = checkingRequestId !== undefined && commandResult === undefined;

  function checkConnection(name: string) {
    setCheckingName(name);
    setCheckingRequestId(libraryStore.checkMcp(name));
  }

  useEffect(() => {
    if (commandResult?.ok) libraryStore.requestSnapshot('mcp', true);
  }, [commandResult]);

  return (
    <Page
      title="MCP"
      actions={<SearchBox label="Tìm máy chủ MCP" value={query} onValue={setQuery} />}
    >
      <Choices label="Bộ lọc" items={TOOL_FILTERS} active={filter} onPick={setFilter} />
      {state.errors.mcp && <Note tone="bad">{state.errors.mcp}</Note>}
      {commandResult && !commandResult.ok && (
        <Note tone="bad">{commandResult.reason ?? 'Không thể kiểm tra kết nối.'}</Note>
      )}
      {snapshot?.reason && <Note tone="bad">{snapshot.reason}</Note>}
      {isLoading && <Note>Đang đọc cấu hình MCP…</Note>}
      {!isLoading && servers.length === 0 && (
        <Empty
          title={snapshot ? 'Không tìm thấy máy chủ MCP' : 'Chưa có máy chủ MCP'}
          {...(snapshot ? { hint: 'Đổi từ khóa hoặc bộ lọc.' } : {})}
        />
      )}
      {servers.length > 0 && (
        <Group label="Máy chủ MCP">
          <ul className="ui-list">
            {servers.map((server) => {
              const address =
                server.transport === 'stdio'
                  ? (server.commandName ?? 'Lệnh không xác định')
                  : (server.endpoint ?? 'Địa chỉ không xác định');
              const checking = isChecking && checkingName === server.name;
              return (
                <li key={server.name} className="ui-row flex-wrap">
                  <div className="min-w-0 flex-1 basis-48">
                    <RowWords
                      name={<span title={server.name}>{server.name}</span>}
                      meta={
                        <span className="font-mono break-all whitespace-normal">{address}</span>
                      }
                    />
                  </div>
                  <span className="ui-trail max-w-full flex-wrap">
                    {server.tools.map((tool) => (
                      <Chip key={tool}>{TOOL_LABELS[tool]}</Chip>
                    ))}
                    <Chip>{TRANSPORT_LABELS[server.transport]}</Chip>
                    <Chip tone={STATUS_TONES[server.status]}>{STATUS_LABELS[server.status]}</Chip>
                    <IconButton
                      icon="plug"
                      label={checking ? 'Đang kiểm tra…' : 'Kiểm tra kết nối'}
                      className={checking ? 'animate-pulse' : ''}
                      onClick={() => checkConnection(server.name)}
                      disabled={isChecking}
                    />
                  </span>
                </li>
              );
            })}
          </ul>
        </Group>
      )}
    </Page>
  );
}
