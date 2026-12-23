import { useEffect, useMemo, useState } from 'react';

import type { LedgerTokenUsage, LedgerTokenUsageRow } from '../../../../core/src/messages.js';
import { CompanyButton } from '../components/CompanyButton.js';
import { Group } from '../components/ui.js';
import { libraryStore } from '../library/libraryClient.js';
import { useLibraryState } from '../library/libraryStore.js';
import { ledgerStore } from './ledgerClient.js';

const KIND_LABELS: Record<LedgerTokenUsageRow['kind'], string> = {
  main: 'Phiên chính',
  subagent: 'Subagent',
  skill: 'Skill',
  plugin: 'Plugin',
};
const KINDS = Object.keys(KIND_LABELS) as LedgerTokenUsageRow['kind'][];
const ROW_LIMIT = 40;

function tokens(value: number): string {
  if (value >= 1_000_000) return `${(value / 1_000_000).toFixed(1)}M`;
  if (value >= 1_000) return `${(value / 1_000).toFixed(1)}k`;
  return String(value);
}

/** Estimated Claude token usage per main session, subagent, skill and plugin (from local transcripts). */
export function LedgerTokenUsageSection({ usage }: { usage: LedgerTokenUsage | undefined }) {
  const [kind, setKind] = useState('');
  const rows = useMemo(
    () => (usage?.rows ?? []).filter((row) => !kind || row.kind === kind).slice(0, ROW_LIMIT),
    [usage, kind],
  );
  return (
    <Group title="Usage token Claude (ước lượng)">
      <label className="flex items-center gap-1.5 text-xs text-text-muted">
        Loại
        <select
          className="ui-input !w-auto"
          value={kind}
          onChange={(event) => setKind(event.target.value)}
        >
          <option value="">Tất cả</option>
          {KINDS.map((name) => (
            <option key={name} value={name}>
              {KIND_LABELS[name]}
            </option>
          ))}
        </select>
      </label>
      <details>
        <summary className="ledger-summary">Cách tính</summary>
        <p className="text-xs text-text-muted">
          Quy đổi theo token input của Sonnet (ghi cache ×1,25, đọc cache ×0,1, output ×5; Opus
          ×5/3, Haiku ×1/3). Không phải cách Anthropic tính hạn mức. Skill/plugin tính phần nội dung
          skill nằm trong ngữ cảnh và chồng lên phiên chính/subagent, nên cộng các dòng sẽ vượt
          100%.
        </p>
      </details>
      {rows.length === 0 ? (
        <p className="text-xs text-text-muted">Chưa có dữ liệu. Bấm "Làm mới thống kê".</p>
      ) : (
        <div className="overflow-x-auto">
          <table className="ledger-table">
            <thead>
              <tr>
                {[
                  'Loại',
                  'Tên',
                  '% usage',
                  'Input',
                  'Ghi cache',
                  'Đọc cache',
                  'Output',
                  'Message',
                  'Model',
                ].map((label, index) => (
                  <th key={label} className={index >= 2 && index <= 7 ? 'ledger-num' : undefined}>
                    {label}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => (
                <tr key={`${row.kind}:${row.name}`}>
                  <td className="text-text-muted">{KIND_LABELS[row.kind]}</td>
                  <td className="font-mono">{row.name}</td>
                  <td className="ledger-num">{(row.share * 100).toFixed(1)}%</td>
                  <td className="ledger-num">{tokens(row.input)}</td>
                  <td className="ledger-num">{tokens(row.cacheWrite)}</td>
                  <td className="ledger-num">{tokens(row.cacheRead)}</td>
                  <td className="ledger-num">{tokens(row.output)}</td>
                  <td className="ledger-num">{row.messages}</td>
                  <td>{row.models.slice(0, 2).join(', ')}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Group>
  );
}

/**
 * Claude skills unused in the window and still loaded in full: one click narrows them to
 * `name-only` (Claude keeps only the name in context until the skill is called).
 */
export function LedgerNameOnlySection({
  candidates,
  days,
}: {
  candidates: readonly string[];
  days: number | null;
}) {
  const library = useLibraryState(libraryStore);
  const [requestId, setRequestId] = useState<string | null>(null);
  const [done, setDone] = useState('');
  const saving = requestId !== null && library.pending[requestId] !== undefined;
  const result = requestId === null ? undefined : library.commandResults[requestId];
  const failure = requestId === null ? undefined : library.errors['command:setSkillMode'];

  useEffect(() => {
    if (requestId === null || !result?.ok) return;
    setDone(result.target || 'không có skill nào cần đổi');
    setRequestId(null);
    // The statistics still list the old candidates until the script runs again.
    ledgerStore.requestToolUsage(true);
  }, [requestId, result]);

  function apply(names: readonly string[]): void {
    setDone('');
    setRequestId(libraryStore.setSkillMode(names));
  }

  return (
    <Group title={`Đề xuất chuyển name-only (Claude): ${candidates.length}`}>
      <p className="text-xs text-text-muted">Ghi vào ~/.claude/settings.json</p>
      <details>
        <summary className="ledger-summary">name-only là gì</summary>
        <p className="text-xs text-text-muted">
          Skill trong ~/.claude/skills không được gọi trong {days ?? '?'} ngày mà vẫn nạp đầy đủ.
          Chuyển name-only: Claude chỉ giữ tên trong ngữ cảnh, vẫn gọi được khi cần. Ghi vào
          skillOverrides của ~/.claude/settings.json.
        </p>
      </details>
      {candidates.length === 0 ? (
        <p className="text-xs text-text-muted">Không có.</p>
      ) : (
        <div className="flex flex-wrap items-center gap-1.5">
          {candidates.map((name) => (
            <button
              key={name}
              type="button"
              className="ui-chip font-mono disabled:opacity-50"
              disabled={saving}
              title={saving ? 'Đang ghi settings.json…' : `Chuyển ${name} sang name-only`}
              onClick={() => apply([name])}
            >
              <span>{name}</span>
            </button>
          ))}
          <CompanyButton
            type="button"
            size="sm"
            variant="accent"
            disabled={saving}
            title={saving ? 'Đang ghi settings.json…' : undefined}
            onClick={() => {
              if (window.confirm(`Chuyển ${candidates.length} skill sang name-only?`))
                apply(candidates);
            }}
          >
            Chuyển tất cả
          </CompanyButton>
        </div>
      )}
      {saving && (
        <p role="status" className="text-xs text-text-muted">
          Đang ghi settings.json…
        </p>
      )}
      {done && (
        <p role="status" className="text-xs text-status-success">
          Đã chuyển name-only: {done}
        </p>
      )}
      {failure && (
        <p role="alert" className="text-xs text-danger">
          {failure}
        </p>
      )}
    </Group>
  );
}
