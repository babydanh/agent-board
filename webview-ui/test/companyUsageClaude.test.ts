import { describe, expect, it } from 'vitest';

import type {
  UsageClaudeAccount,
  UsageClaudeMessage,
  UsageStatsMessage,
} from '../../core/src/messages.js';
import {
  accountCountText,
  claudeAccountLabel,
  claudeDailyPoints,
  claudeEmptyText,
  claudeProgressText,
  claudeTokenTotal,
  ompEmptyText,
} from '../src/company/usage/usageClaude.js';
import {
  claudeRefreshMs,
  USAGE_CLAUDE_PENDING_REFRESH_MS,
  USAGE_STATS_REFRESH_MS,
} from '../src/company/usage/usageRefresh.js';

const T0 = '2026-11-09T05:00:00.000Z';
const tokens = { input: 1, output: 2, cacheRead: 30, cacheWrite: 4 };

function account(overrides: Partial<UsageClaudeAccount> = {}): UsageClaudeAccount {
  return { account: '1', sessions: 1, requests: 2, tokens, daily: [], ...overrides };
}

function claude(overrides: Partial<UsageClaudeMessage> = {}): UsageClaudeMessage {
  return {
    type: 'usageClaude',
    requestId: 'r',
    generatedAt: T0,
    days: 7,
    sinceAt: T0,
    complete: true,
    scannedBytes: 10,
    totalBytes: 10,
    accounts: [account()],
    ...overrides,
  };
}

describe('TC-USAGE-13 Claude Code account rows', () => {
  it('names a mapped account accN and the unmapped bucket in plain Vietnamese', () => {
    expect(claudeAccountLabel(account({ account: '3' }))).toBe('acc3');
    expect(claudeAccountLabel({ sessions: 1, requests: 1, tokens, daily: [] })).toBe(
      'Không rõ tài khoản',
    );
  });

  it('adds every token bucket into one total', () => {
    expect(claudeTokenTotal(tokens)).toBe(37);
  });

  it('counts Claude accounts apart from the unmapped bucket, plus the omp accounts', () => {
    const rows = [
      account({ account: '1' }),
      account({ account: '2' }),
      account({ account: undefined }),
    ];
    expect(accountCountText(rows, 1)).toBe('2 tài khoản Claude · 1 tài khoản omp');
    expect(accountCountText(rows, null)).toBe('2 tài khoản Claude');
    expect(accountCountText(null, 2)).toBe('2 tài khoản omp');
  });

  it('turns each day into a chart point at local midnight carrying the day total', () => {
    const points = claudeDailyPoints(
      account({ daily: [{ day: '2026-11-08', requests: 3, tokens }] }),
    );
    expect(points).toEqual([
      {
        timestamp: new Date(2026, 10, 8).toISOString(),
        requests: 3,
        errors: 0,
        tokens: 37,
        cost: 0,
      },
    ]);
  });
});

describe('TC-USAGE-13 Claude Code and omp empty states', () => {
  it('says the window was idle and when the last request was', () => {
    const idle = claude({
      accounts: [account({ requests: 0, sessions: 0 })],
      lastActivityAt: new Date(2026, 10, 1, 17, 54).toISOString(),
    });
    expect(claudeEmptyText(idle)).toBe(
      'Claude Code không có lượt nào trong 7 ngày qua — lần cuối 01-11.',
    );
    expect(claudeEmptyText(claude())).toBeNull();
    expect(claudeEmptyText(claude({ accounts: [] }))).toBe(
      'Chưa đọc được lượt Claude Code nào trong ~/.claude/projects.',
    );
  });

  it('reports a partial read with its share so the numbers are read as still growing', () => {
    expect(claudeProgressText(claude({ complete: false, scannedBytes: 25, totalBytes: 100 }))).toBe(
      'Đang đọc transcript Claude Code… 25% — số liệu còn tăng.',
    );
    expect(claudeProgressText(claude())).toBeNull();
  });

  it('says omp had no session in the window and names its last day', () => {
    const stats = {
      overall: { totalRequests: 0 },
      lastActivityAt: new Date(2026, 10, 1, 17, 54).toISOString(),
    } as Pick<UsageStatsMessage, 'overall' | 'lastActivityAt'>;
    expect(ompEmptyText(stats)).toBe('omp không có phiên nào trong khoảng này — lần cuối 01-11.');
    expect(ompEmptyText({ overall: stats.overall })).toBe(
      'omp chưa ghi yêu cầu nào vào ~/.omp/stats.db.',
    );
    expect(ompEmptyText({ ...stats, overall: { ...stats.overall, totalRequests: 1 } })).toBeNull();
  });
});

describe('TC-USAGE-15 Claude Code refresh', () => {
  it('asks again soon while transcripts are still being read, else on the stats schedule', () => {
    expect(claudeRefreshMs(claude({ complete: false }))).toBe(USAGE_CLAUDE_PENDING_REFRESH_MS);
    expect(claudeRefreshMs(claude())).toBe(USAGE_STATS_REFRESH_MS);
    expect(claudeRefreshMs(null)).toBe(USAGE_STATS_REFRESH_MS);
    expect(USAGE_CLAUDE_PENDING_REFRESH_MS).toBeLessThan(USAGE_STATS_REFRESH_MS);
  });
});
