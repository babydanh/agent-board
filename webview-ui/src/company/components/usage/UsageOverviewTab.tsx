/**
 * UsageOverviewTab: the summary of the chosen window. Claude Code usage per account comes first,
 * since it is where the daily spend is. Then the omp history read from ~/.omp/stats.db: the dates it
 * really covers (or why it is empty), five figures, the daily chart beside the models list. Below,
 * the limit windows nearest their cap across all omp accounts.
 */

import type {
  UsageClaudeMessage,
  UsageLimitsMessage,
  UsageStatsMessage,
} from '../../../../../core/src/messages.js';
import { ompEmptyText } from '../../usage/usageClaude.js';
import type { UsageSlot, UsageStatsRange } from '../../usage/usageState.js';
import { UsageCard } from './UsageCard.js';
import { UsageClaudeSection } from './UsageClaudeSection.js';
import { UsageKpis } from './UsageKpis.js';
import { UsageModelList } from './UsageModelList.js';
import { UsageNearLimit } from './UsageNearLimit.js';
import { UsageSection } from './UsageSection.js';
import { parseTime, WHEN_FORMAT } from './usageTime.js';
import { UsageTimeChart } from './UsageTimeChart.js';

interface UsageOverviewTabProps {
  stats: UsageSlot<UsageStatsMessage>;
  claude: UsageSlot<UsageClaudeMessage>;
  limits: UsageSlot<UsageLimitsMessage>;
  range: UsageStatsRange;
}

export function UsageOverviewTab({ stats, claude, limits, range }: UsageOverviewTabProps) {
  const data = stats.data;
  const ompAccounts = limits.data === null ? null : limits.data.snapshots.length;
  return (
    <div className="flex flex-col gap-4">
      <UsageClaudeSection slot={claude} range={range} ompAccounts={ompAccounts} />
      <h2 className="text-sm font-semibold text-text">Lịch sử omp</h2>
      <UsageSection
        hasData={data !== null}
        loading={stats.loading}
        errorMessage={stats.errorMessage}
      >
        {data !== null && (
          <div className="flex flex-col gap-4">
            <CoverageNote stats={data} />
            <UsageKpis totals={data.overall} />
            <div className="grid gap-4 lg:grid-cols-[minmax(0,1fr)_minmax(0,22rem)]">
              <UsageCard title="Token theo ngày">
                <UsageTimeChart points={data.timeSeries} />
              </UsageCard>
              <UsageCard title="Theo mô hình">
                <UsageModelList rows={data.byModel} />
              </UsageCard>
            </div>
          </div>
        )}
      </UsageSection>
      <UsageSection
        hasData={limits.data !== null}
        loading={limits.loading}
        errorMessage={limits.errorMessage}
      >
        {limits.data !== null && (
          <UsageCard title="Giới hạn sắp chạm" aside="Cao nhất trên mọi tài khoản">
            <UsageNearLimit snapshots={limits.data.snapshots} />
          </UsageCard>
        )}
      </UsageSection>
    </div>
  );
}

function CoverageNote({ stats }: { stats: UsageStatsMessage }) {
  const empty = ompEmptyText(stats);
  const first = parseTime(stats.overall.firstAt);
  const last = parseTime(stats.overall.lastAt);
  if (empty !== null || first === null || last === null) {
    return <p className="text-2xs text-text-muted">{empty ?? 'Chưa có yêu cầu nào.'}</p>;
  }
  return (
    <p className="text-2xs tabular-nums text-text-muted">
      Dữ liệu phủ từ {WHEN_FORMAT.format(first)} đến {WHEN_FORMAT.format(last)}.
    </p>
  );
}
