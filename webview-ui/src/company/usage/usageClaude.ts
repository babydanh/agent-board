/**
 * usageClaude: Claude Code usage per account and the omp history, shaped for the overview: account
 * names, totals, chart points per day, and the plain-Vietnamese notes that say why a section is empty.
 *
 * Pure: no network, no DOM.
 */

import type {
  UsageClaudeAccount,
  UsageClaudeMessage,
  UsageClaudeTokens,
  UsageStatsTimePoint,
  UsageStatsTotals,
} from '../../../../core/src/messages.js';

/** Shown for sessions ~/.claude-session-acc.json does not name. */
export const UNMAPPED_ACCOUNT_LABEL = 'Không rõ tài khoản';

const PERCENT = 100;

export function claudeAccountLabel(row: UsageClaudeAccount): string {
  return row.account === undefined ? UNMAPPED_ACCOUNT_LABEL : `acc${row.account}`;
}

export function claudeTokenTotal(tokens: UsageClaudeTokens): number {
  return tokens.input + tokens.output + tokens.cacheRead + tokens.cacheWrite;
}

/** How many accounts the page knows: Claude accounts (not the unmapped bucket), then omp ones. */
export function accountCountText(
  claudeRows: readonly UsageClaudeAccount[] | null,
  ompAccounts: number | null,
): string {
  const parts: string[] = [];
  if (claudeRows !== null) {
    const known = claudeRows.filter((row) => row.account !== undefined).length;
    parts.push(`${known} tài khoản Claude`);
  }
  if (ompAccounts !== null) parts.push(`${ompAccounts} tài khoản omp`);
  return parts.join(' · ');
}

/** One chart point per day at local midnight, its tokens the day's total. Claude Code reports no cost. */
export function claudeDailyPoints(row: UsageClaudeAccount): UsageStatsTimePoint[] {
  return row.daily.map((day) => {
    const [year, month, date] = day.day.split('-').map(Number);
    return {
      timestamp: new Date(year, month - 1, date).toISOString(),
      requests: day.requests,
      errors: 0,
      tokens: claudeTokenTotal(day.tokens),
      cost: 0,
    };
  });
}

/** `01-11`: the day and month of an ISO time in local time. */
function dayMonth(iso: string): string {
  const at = new Date(iso);
  const day = String(at.getDate()).padStart(2, '0');
  const month = String(at.getMonth() + 1).padStart(2, '0');
  return `${day}-${month}`;
}

/** Why the Claude Code section shows no usage, or null when it has some. */
export function claudeEmptyText(reply: UsageClaudeMessage): string | null {
  if (reply.accounts.some((row) => row.requests > 0)) return null;
  if (reply.lastActivityAt === undefined && reply.accounts.length === 0) {
    return 'Chưa đọc được lượt Claude Code nào trong ~/.claude/projects.';
  }
  const last =
    reply.lastActivityAt === undefined ? '' : ` — lần cuối ${dayMonth(reply.lastActivityAt)}`;
  return `Claude Code không có lượt nào trong ${reply.days} ngày qua${last}.`;
}

/** A note while the server is still reading transcripts, or null once the window is read. */
export function claudeProgressText(reply: UsageClaudeMessage): string | null {
  if (reply.complete) return null;
  const share =
    reply.totalBytes > 0 ? Math.floor((reply.scannedBytes / reply.totalBytes) * PERCENT) : 0;
  return `Đang đọc transcript Claude Code… ${share}% — số liệu còn tăng.`;
}

/** Why the omp section shows no usage, or null when it has some. */
export function ompEmptyText(stats: {
  overall: Pick<UsageStatsTotals, 'totalRequests'>;
  lastActivityAt?: string;
}): string | null {
  if (stats.overall.totalRequests > 0) return null;
  if (stats.lastActivityAt === undefined) return 'omp chưa ghi yêu cầu nào vào ~/.omp/stats.db.';
  return `omp không có phiên nào trong khoảng này — lần cuối ${dayMonth(stats.lastActivityAt)}.`;
}
