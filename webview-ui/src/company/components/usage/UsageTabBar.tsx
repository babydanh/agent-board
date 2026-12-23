/**
 * UsageTabBar: the page's three tabs, and the window the shown tab reads: the overview's range
 * (7 ngày, 30 ngày, Tất cả) or the history window of the other tabs. Each button's pressed state
 * names it, so the current choice reads without colour.
 */

import { HISTORY_DAY_LABELS, STATS_RANGE_LABELS } from '../../usage/usageLabels.js';
import { USAGE_TABS, type UsageTab } from '../../usage/usageRoute.js';
import {
  USAGE_HISTORY_DAYS,
  USAGE_STATS_RANGES,
  type UsageHistoryDays,
  type UsageStatsRange,
} from '../../usage/usageState.js';
import { Choices } from '../ui.js';

const TAB_LABELS: Record<UsageTab, string> = {
  overview: 'Tổng quan',
  limits: 'Giới hạn',
  details: 'Chi tiết',
};

interface UsageTabBarProps {
  tab: UsageTab;
  onSelectTab: (tab: UsageTab) => void;
  days: UsageHistoryDays;
  onSelectDays: (days: UsageHistoryDays) => void;
  range: UsageStatsRange;
  onSelectRange: (range: UsageStatsRange) => void;
}

export function UsageTabBar({
  tab,
  onSelectTab,
  days,
  onSelectDays,
  range,
  onSelectRange,
}: UsageTabBarProps) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-2">
      <Choices
        label="Trang sử dụng"
        items={USAGE_TABS.map((option) => ({ id: option, label: TAB_LABELS[option] }))}
        active={tab}
        onPick={onSelectTab}
      />
      {tab === 'overview' ? (
        <Choices
          label="Khoảng thời gian"
          items={USAGE_STATS_RANGES.map((option) => ({
            id: option,
            label: STATS_RANGE_LABELS[option],
          }))}
          active={range}
          onPick={onSelectRange}
        />
      ) : (
        <Choices
          label="Khoảng thời gian"
          items={USAGE_HISTORY_DAYS.map((option) => ({
            id: option,
            label: HISTORY_DAY_LABELS[option],
          }))}
          active={days}
          onPick={onSelectDays}
        />
      )}
    </div>
  );
}
