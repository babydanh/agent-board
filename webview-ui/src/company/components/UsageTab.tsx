/**
 * UsageTab: what a session cost and what the company has spent so far. Provider
 * quota is per account and reads in the top bar's status pill, not here.
 */

import type { CompanyClient } from '../companyClient.js';
import { cacheHitRate, summarizeUsage, usageByModel, usageForSession } from '../usageView.js';
import { useCompanyState } from '../useCompanyState.js';

export function UsageTab({ client, sessionId }: { client: CompanyClient; sessionId: string }) {
  const state = useCompanyState(client);
  const records = Object.values(state.usage);
  const sessionRecords = records.filter((record) => record.sessionId === sessionId);
  const totals = usageForSession(records, sessionId);
  const hit = cacheHitRate(sessionRecords);
  const company = summarizeUsage(records);
  if (records.length === 0) return <p className="text-xs text-text-muted">Chưa có số liệu.</p>;

  return (
    <div className="flex flex-col gap-3 text-xs">
      <section aria-label="Phiên này" className="ui-section">
        <h4 className="font-semibold text-text-secondary">Phiên này</h4>
        <dl className="ui-facts tabular-nums">
          <dt>Vào</dt>
          <dd className="text-right">{totals.input}</dd>
          <dt>Ra</dt>
          <dd className="text-right">{totals.output}</dd>
          <dt>Đọc bộ nhớ đệm</dt>
          <dd className="text-right">{totals.cacheRead}</dd>
          <dt>Ghi bộ nhớ đệm</dt>
          <dd className="text-right">{totals.cacheWrite}</dd>
          <dt>Chi phí</dt>
          <dd className="text-right">
            {totals.costUsd === null ? 'không có' : `$${totals.costUsd.toFixed(4)}`}
          </dd>
          <dt>Trúng bộ nhớ đệm</dt>
          <dd className="text-right">
            {hit.rate === null
              ? 'không có (không có dữ liệu nào để chia)'
              : `${Math.round(hit.rate * 100)}% trong ${hit.denominator} token`}
          </dd>
        </dl>
        {usageByModel(sessionRecords).map((row) => (
          <p key={`${row.provider}/${row.model}`} className="break-words text-text-muted">
            <span className="font-mono">
              {row.provider}/{row.model}
            </span>
            : {row.totals.input} vào / {row.totals.output} ra,{' '}
            {row.totals.costUsd === null ? 'chi phí không có' : `$${row.totals.costUsd.toFixed(4)}`}
          </p>
        ))}
      </section>

      <section aria-label="Tổng công ty" className="ui-section">
        <h4
          className="font-semibold text-text-secondary"
          title={`${records.length} bản ghi đã nhận`}
        >
          Công ty tính đến giờ <span className="ui-count">{records.length} bản ghi</span>
        </h4>
        <dl className="ui-facts tabular-nums">
          <dt>Vào</dt>
          <dd className="text-right">{company.input}</dd>
          <dt>Ra</dt>
          <dd className="text-right">{company.output}</dd>
          <dt>Đọc bộ nhớ đệm</dt>
          <dd className="text-right">{company.cacheRead}</dd>
        </dl>
      </section>
    </div>
  );
}
