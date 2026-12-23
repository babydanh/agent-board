import { useEffect, useMemo, useState } from 'react';

import type { LedgerToolUsageRow } from '../../../../core/src/messages.js';
import { CompanyButton } from '../components/CompanyButton.js';
import { Chip, Group } from '../components/ui.js';
import { ledgerStore } from './ledgerClient.js';
import { formatLedgerStamp } from './ledgerFormat.js';
import type { LedgerState } from './ledgerStore.js';
import { LedgerNameOnlySection, LedgerTokenUsageSection } from './LedgerTokenUsage.js';

const CLIS = ['omp', 'claude', 'agy'] as const;
const KINDS = ['skill', 'mcp', 'tool'] as const;

export function LedgerToolUsageTab({ ledger }: { ledger: LedgerState }) {
  const usage = ledger.toolUsage;
  useEffect(() => {
    if (usage === null) {
      ledgerStore.requestToolUsage(false);
      return undefined;
    }
    if (!usage.running) return undefined;
    const timer = window.setTimeout(() => ledgerStore.requestToolUsage(false), 1000);
    return () => window.clearTimeout(timer);
  }, [usage]);
  const [cli, setCli] = useState('');
  const [kind, setKind] = useState('');
  const [expanded, setExpanded] = useState<string | null>(null);
  const rows = useMemo(
    () =>
      (usage?.rows ?? [])
        .filter((row) => (!cli || row.cli === cli) && (!kind || row.kind === kind))
        .sort((a, b) => b.err - a.err || b.calls - a.calls || a.name.localeCompare(b.name)),
    [usage, cli, kind],
  );
  return (
    <div className="flex flex-col gap-3">
      <Group
        title="Thống kê tool"
        actions={
          <CompanyButton
            type="button"
            size="sm"
            disabled={ledger.latest.toolUsage !== null}
            title={ledger.latest.toolUsage !== null ? 'Đang làm mới…' : undefined}
            onClick={() => ledgerStore.requestToolUsage(true)}
          >
            Làm mới thống kê
          </CompanyButton>
        }
      >
        {(ledger.latest.toolUsage !== null || usage?.running) && (
          <p role="status" className="text-xs text-text-muted">
            Đang làm mới…
          </p>
        )}
        {usage?.reason && (
          <p role={usage.ok ? 'status' : 'alert'} className="text-xs text-danger">
            {usage.reason}
          </p>
        )}
        <div className="flex flex-wrap items-center gap-2 text-xs text-text-muted">
          <label className="flex items-center gap-1.5">
            CLI
            <select
              className="ui-input !w-auto"
              value={cli}
              onChange={(event) => setCli(event.target.value)}
            >
              <option value="">Tất cả</option>
              {CLIS.map((name) => (
                <option key={name}>{name}</option>
              ))}
            </select>
          </label>
          <label className="flex items-center gap-1.5">
            Loại
            <select
              className="ui-input !w-auto"
              value={kind}
              onChange={(event) => setKind(event.target.value)}
            >
              <option value="">Tất cả</option>
              {KINDS.map((name) => (
                <option key={name}>{name}</option>
              ))}
            </select>
          </label>
          {usage?.generatedAt && (
            <span className="ml-auto">
              Sinh lúc {formatLedgerStamp(usage.generatedAt)}, {usage.days} ngày
            </span>
          )}
        </div>
        {usage && (
          <div className="flex flex-wrap items-center gap-1 text-xs text-text-muted">
            Transcript
            {CLIS.map((name) => (
              <Chip key={name}>
                {name} {usage.transcripts[name] ?? 0}
              </Chip>
            ))}
          </div>
        )}
        <div className="overflow-x-auto">
          <table className="ledger-table">
            <thead>
              <tr>
                {['CLI / loại', 'Tên', 'Lượt gọi', 'Lỗi', '% lỗi', 'Phiên', 'Lần cuối'].map(
                  (label, index) => (
                    <th key={label} className={index >= 2 ? 'ledger-num' : undefined}>
                      {label}
                    </th>
                  ),
                )}
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => (
                <UsageRow
                  key={`${row.cli}:${row.kind}:${row.name}`}
                  row={row}
                  expanded={expanded === `${row.cli}:${row.kind}:${row.name}`}
                  onToggle={() =>
                    setExpanded(
                      expanded === `${row.cli}:${row.kind}:${row.name}`
                        ? null
                        : `${row.cli}:${row.kind}:${row.name}`,
                    )
                  }
                />
              ))}
            </tbody>
          </table>
        </div>
      </Group>
      <LedgerTokenUsageSection usage={usage?.tokenUsage} />
      <Group title="Skill đã cài mà không ai dùng">
        <div className="ui-list">
          {['omp', 'claude'].map((name) => {
            const skills = usage?.unusedSkills[name] ?? [];
            return (
              <details key={name} className="rounded-xl bg-raised px-3">
                <summary className="ledger-summary">
                  {name}
                  <span className="ui-count">{skills.length}</span>
                </summary>
                <p className="pb-2 text-xs break-words text-text-muted">
                  {skills.join(', ') || 'Không có'}
                </p>
              </details>
            );
          })}
        </div>
      </Group>
      <LedgerNameOnlySection
        candidates={usage?.nameOnlyCandidates ?? []}
        days={usage?.days ?? null}
      />
    </div>
  );
}

function UsageRow({
  row,
  expanded,
  onToggle,
}: {
  row: LedgerToolUsageRow;
  expanded: boolean;
  onToggle: () => void;
}) {
  const resultCount = row.ok + row.err;
  return (
    <>
      <tr data-press="true" onClick={onToggle}>
        <td className="text-text-muted">
          {row.cli} / {row.kind}
        </td>
        <td className="font-mono">{row.name}</td>
        <td className="ledger-num">{row.calls}</td>
        <td className={`ledger-num ${row.err > 0 ? 'text-danger' : ''}`}>{row.err}</td>
        <td className="ledger-num">
          {resultCount
            ? `${((row.err / resultCount) * 100).toFixed(1)}% (${row.err}/${resultCount})`
            : '—'}
        </td>
        <td className="ledger-num">{row.sessions}</td>
        <td className="ledger-num">{formatLedgerStamp(row.last)}</td>
      </tr>
      {expanded && (
        <tr>
          <td colSpan={7} className="whitespace-normal">
            <strong>Lỗi thường gặp:</strong>{' '}
            {row.topErrors.length ? (
              <ul>
                {row.topErrors.map((item, index) => (
                  <li key={`${String(item[0])}-${index}`}>
                    {String(item[0])} ({String(item[1])})
                  </li>
                ))}
              </ul>
            ) : (
              <span> Không có lỗi ghi nhận.</span>
            )}
          </td>
        </tr>
      )}
    </>
  );
}
