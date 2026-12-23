/**
 * UsageClaudeSection: Claude Code token usage per account for the overview's window. The account
 * count heads it, a sortable table gives each account's four token kinds, and one daily chart per
 * account that used tokens follows. Sessions no account map names show as "Không rõ tài khoản",
 * never guessed into an account. While the server is still reading transcripts, a note says so.
 */

import type { UsageClaudeAccount, UsageClaudeMessage } from '../../../../../core/src/messages.js';
import {
  accountCountText,
  claudeAccountLabel,
  claudeDailyPoints,
  claudeEmptyText,
  claudeProgressText,
  claudeTokenTotal,
} from '../../usage/usageClaude.js';
import { formatCount, formatTokens } from '../../usage/usageFormat.js';
import type { UsageSlot, UsageStatsRange } from '../../usage/usageState.js';
import { UsageCard } from './UsageCard.js';
import { UsageSection } from './UsageSection.js';
import { type UsageColumn, UsageTable } from './UsageTable.js';
import { UsageTimeChart } from './UsageTimeChart.js';

const WINDOW_NOTE: Record<UsageStatsRange, string> = {
  '7d': '7 ngày gần nhất',
  '30d': '30 ngày gần nhất',
  all: '30 ngày gần nhất',
};

const tokenColumn = (
  key: string,
  label: string,
  pick: (row: UsageClaudeAccount) => number,
): UsageColumn<UsageClaudeAccount> => ({
  key,
  label,
  align: 'end',
  sortValue: pick,
  cell: (row) => formatTokens(pick(row)),
});

const COLUMNS: readonly UsageColumn<UsageClaudeAccount>[] = [
  {
    key: 'account',
    label: 'Tài khoản',
    textual: true,
    sortValue: (row) => claudeAccountLabel(row),
    cell: (row) => claudeAccountLabel(row),
  },
  tokenColumn('input', 'Vào', (row) => row.tokens.input),
  tokenColumn('output', 'Ra', (row) => row.tokens.output),
  tokenColumn('cacheRead', 'Đọc đệm', (row) => row.tokens.cacheRead),
  tokenColumn('cacheWrite', 'Ghi đệm', (row) => row.tokens.cacheWrite),
  tokenColumn('total', 'Tổng', (row) => claudeTokenTotal(row.tokens)),
  {
    key: 'requests',
    label: 'Lượt',
    align: 'end',
    sortValue: (row) => row.requests,
    cell: (row) => formatCount(row.requests),
  },
];

interface UsageClaudeSectionProps {
  slot: UsageSlot<UsageClaudeMessage>;
  range: UsageStatsRange;
  /** Accounts omp reports limits for; null until the limits arrive. */
  ompAccounts: number | null;
}

export function UsageClaudeSection({ slot, range, ompAccounts }: UsageClaudeSectionProps) {
  const data = slot.data;
  return (
    <UsageSection hasData={data !== null} loading={slot.loading} errorMessage={slot.errorMessage}>
      {data !== null && (
        <UsageCard
          title="Claude Code theo tài khoản"
          aside={
            <span
              {...(range === 'all'
                ? { title: 'Claude Code chỉ giữ transcript khoảng 30 ngày' }
                : {})}
            >
              {WINDOW_NOTE[range]}
            </span>
          }
        >
          <ClaudeBody data={data} ompAccounts={ompAccounts} />
        </UsageCard>
      )}
    </UsageSection>
  );
}

function ClaudeBody({
  data,
  ompAccounts,
}: {
  data: UsageClaudeMessage;
  ompAccounts: number | null;
}) {
  const progress = claudeProgressText(data);
  const empty = claudeEmptyText(data);
  const used = data.accounts.filter((row) => row.requests > 0);
  const unmapped = used.some((row) => row.account === undefined);
  return (
    <div className="flex flex-col gap-3">
      <p className="ui-meta">{accountCountText(data.accounts, ompAccounts)}</p>
      {progress !== null && (
        <p role="status" className="ui-note" data-tone="warn">
          {progress}
        </p>
      )}
      {empty !== null ? (
        <p className="ui-meta">{empty}</p>
      ) : (
        <>
          <UsageTable
            caption="Token Claude Code theo tài khoản"
            rows={data.accounts}
            columns={COLUMNS}
            defaultKey="total"
            rowKey={(row) => row.account ?? ''}
          />
          {unmapped && (
            <p
              className="text-xs text-text-muted"
              title="Phiên không có trong ~/.claude-session-acc.json (tệp này chỉ ghi khi đổi tài khoản bằng doi_claude), nên không gán bừa cho tài khoản nào."
            >
              "Không rõ tài khoản": phiên chưa được ghi tài khoản
            </p>
          )}
          {used.length > 0 && (
            <details>
              <summary className="cursor-pointer text-xs text-text-muted">
                Biểu đồ theo tài khoản
              </summary>
              <div className="mt-2 grid gap-3 lg:grid-cols-2">
                {used.map((row) => (
                  <div key={row.account ?? ''} className="flex min-w-0 flex-col gap-1.5">
                    <h3 className="ui-section-title">
                      {claudeAccountLabel(row)}
                      <span className="ui-count">
                        {formatTokens(claudeTokenTotal(row.tokens))} token
                      </span>
                    </h3>
                    <UsageTimeChart
                      points={claudeDailyPoints(row)}
                      showCost={false}
                      label={`Token mỗi ngày của ${claudeAccountLabel(row)}`}
                    />
                  </div>
                ))}
              </div>
            </details>
          )}
        </>
      )}
    </div>
  );
}
