import { useMemo, useState } from 'react';

import { AGENT_ENGINES } from '../../../../core/src/agentEngines.js';
import type { FleetMachineSnapshot, LedgerSession } from '../../../../core/src/messages.js';
import {
  buildUnifiedAgentSessions,
  filterUnifiedAgentSessions,
  type UnifiedAgentEngine,
  type UnifiedAgentStatus,
} from '../agentSessions.js';
import { cloudNodeId } from '../fleet/cloudNodes.js';
import { AgentFace } from './AgentFace.js';
import { CompanyButton } from './CompanyButton.js';
import type { DotTone } from './StatusDot.js';
import { Chip, Empty, Note } from './ui.js';

const STATUS_TONE: Readonly<Record<UnifiedAgentStatus, DotTone>> = {
  running: 'working',
  idle: 'idle',
  ended: 'parked',
};

export interface AgentSessionsPageProps {
  readonly localSessions: readonly LedgerSession[];
  readonly machines: readonly FleetMachineSnapshot[];
  readonly onRefreshFleet: () => void;
  readonly fleetAvailable: boolean;
  readonly localAvailable: boolean;
}

export function AgentSessionsPage({
  localSessions,
  machines,
  onRefreshFleet,
  fleetAvailable,
  localAvailable,
}: AgentSessionsPageProps) {
  const [engine, setEngine] = useState<UnifiedAgentEngine | 'all'>('all');
  const [machine, setMachine] = useState<string | 'all'>('all');
  const rows = useMemo(
    () => buildUnifiedAgentSessions(localSessions, machines),
    [localSessions, machines],
  );
  const filtered = useMemo(
    () => filterUnifiedAgentSessions(rows, { engine, machine }),
    [rows, engine, machine],
  );
  const machineNames = [...new Set(rows.map((row) => row.machine))];

  return (
    <main className="ui-page company-shell-page" aria-label="Phiên agent">
      <header className="ui-page-head">
        <h1 className="ui-title">Phiên</h1>
        <span className="ui-count">
          {filtered.length}/{rows.length} phiên
        </span>
        <div className="ui-page-actions">
          <select
            aria-label="Lọc theo công cụ"
            title="Công cụ"
            className="ui-input w-auto"
            value={engine}
            onChange={(event) => setEngine(event.target.value as UnifiedAgentEngine | 'all')}
          >
            <option value="all">Mọi công cụ</option>
            {AGENT_ENGINES.map((provider) => (
              <option key={provider.id} value={provider.id}>
                {provider.label}
              </option>
            ))}
            <option value="unknown">Không rõ</option>
          </select>
          <select
            aria-label="Lọc theo máy"
            title="Máy"
            className="ui-input w-auto max-w-full"
            value={machine}
            onChange={(event) => setMachine(event.target.value)}
          >
            <option value="all">Tất cả máy</option>
            {machineNames.map((name) => (
              <option key={name} value={name}>
                {name === 'local' ? 'Máy này' : name}
              </option>
            ))}
          </select>
          <CompanyButton
            type="button"
            onClick={onRefreshFleet}
            disabled={!fleetAvailable}
            title={fleetAvailable ? undefined : 'Chưa kết nối Fleet'}
          >
            Làm mới máy Cloud
          </CompanyButton>
        </div>
      </header>
      <div className="ui-page-body">
        {!localAvailable && <Note tone="warn">activity.db chưa khả dụng</Note>}
        {filtered.length === 0 ? (
          <Empty title="Không có phiên phù hợp với bộ lọc." />
        ) : (
          <div className="ui-group">
            <ul aria-label="Danh sách phiên" className="ui-list">
              {filtered.map((row) => {
                const cloud = row.source === 'cloud';
                const machineName = row.machine === 'local' ? 'Máy này' : row.machine;
                return (
                  <li key={`${row.source}/${row.machine}/${row.sessionId}`} className="ui-row">
                    <span className="ui-lead">
                      <AgentFace
                        id={cloud ? cloudNodeId(row.machine, row.sessionId) : row.sessionId}
                        tone={STATUS_TONE[row.status]}
                        size="lg"
                        cloud={cloud}
                      />
                    </span>
                    <span className="ui-words">
                      <span className="ui-name" title={row.name}>
                        {row.name}
                      </span>
                      <span className="flex min-w-0 flex-wrap gap-x-2 text-xs text-text-muted">
                        <span>{row.engineLabel}</span>
                        <span title={machineName}>{machineName}</span>
                        <span className="min-w-0 truncate" title={row.branch ?? undefined}>
                          {row.branch ?? 'Chưa rõ nhánh'}
                        </span>
                        {row.cwd !== '' && (
                          <span className="min-w-0 break-all font-mono" title={row.cwd}>
                            {row.cwd}
                          </span>
                        )}
                      </span>
                    </span>
                    <span className="ui-trail">
                      {row.status === 'running' ? (
                        <Chip tone="good">đang chạy</Chip>
                      ) : (
                        <span className="text-xs text-text-muted">
                          {row.status === 'idle' ? 'rảnh' : 'đã kết thúc'}
                        </span>
                      )}
                    </span>
                  </li>
                );
              })}
            </ul>
          </div>
        )}
      </div>
    </main>
  );
}
