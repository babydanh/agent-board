/**
 * UsageRefreshPill: when the page next asks the server for fresh reports, counted down to the
 * second. The countdown follows the soonest of the three report schedules.
 */

import { formatCountdownClock } from '../../usage/usageFormat.js';
import { Chip } from '../ui.js';
import { useNowMs } from './useNowMs.js';

interface UsageRefreshPillProps {
  nextDueAt: () => number;
}

export function UsageRefreshPill({ nextDueAt }: UsageRefreshPillProps) {
  const nowMs = useNowMs(1_000);
  const remainingMs = Math.max(0, nextDueAt() - nowMs);
  return (
    <Chip title="Trang tự làm mới số liệu khi đang hiện">
      Tự làm mới {formatCountdownClock(remainingMs)}
    </Chip>
  );
}
