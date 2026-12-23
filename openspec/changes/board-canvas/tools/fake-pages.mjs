/**
 * What the made-up Board server says for the pages and panels: usage, library, git ledger, OpenSpec,
 * changes, files, terminals. Everything here is invented.
 */
const now = Date.now();
const ago = (minutes) => new Date(now - minutes * 60_000).toISOString();
const DAY = 1440;

const totals = (requests, cost) => ({
  totalRequests: requests,
  successfulRequests: requests - Math.round(requests / 60),
  failedRequests: Math.round(requests / 60),
  errorRate: 1 / 60,
  totalInputTokens: requests * 1900,
  totalOutputTokens: requests * 640,
  totalCacheReadTokens: requests * 41_000,
  totalCacheWriteTokens: requests * 2100,
  cacheRate: 0.91,
  cacheSavings: cost * 3.1,
  totalCost: cost,
  unpricedRequests: 0,
  totalPremiumRequests: 0,
  avgDuration: 8200,
  avgTtft: 1240,
  avgTokensPerSecond: 71,
  firstAt: ago(30 * DAY),
  lastAt: ago(2),
});
const MODELS = [
  ['claude-opus-5-5', 'anthropic', 4120, 182.4],
  ['claude-sonnet-5', 'anthropic', 6380, 64.1],
  ['gpt-6-luna', 'openai', 1910, 22.7],
  ['gemini-4-pro', 'google', 840, 6.2],
];
const days = Array.from({ length: 30 }, (_, index) => 29 - index);
const wave = (day, scale) => Math.round(scale * (0.55 + 0.45 * Math.abs(Math.sin(day * 1.7))));

const window = (id, label, usedFraction, minutes, durationMs) => ({
  id,
  label,
  windowLabel: label,
  durationMs,
  usedFraction,
  resetAt: new Date(now + minutes * 60_000).toISOString(),
  reportedUnit: 'percent',
  status: usedFraction > 0.9 ? 'exhausted' : usedFraction > 0.75 ? 'warning' : 'ok',
});
const quota = (provider, accountLabel, five, week) => ({
  provider,
  accountId: accountLabel,
  accountLabel,
  fetchedAt: ago(1),
  status: 'available',
  windows: [
    window('5h', '5 giờ', five, 96, 5 * 3_600_000),
    window('7d', '7 ngày', week, 3 * DAY, 7 * 86_400_000),
  ],
});

const usage = {
  usageLimitsRequest: () => ({
    type: 'usageLimits',
    generatedAt: ago(1),
    status: 'available',
    cached: false,
    snapshots: [
      quota('anthropic', 'chinh@example.com', 0.42, 0.63),
      quota('anthropic', 'phu@example.com', 0.93, 0.81),
      quota('openai-codex', 'chinh@example.com', 0.12, 0.3),
      quota('google', 'chinh@example.com', 0.05, 0.08),
    ],
    capacity: [
      {
        provider: 'anthropic',
        window: '5 giờ',
        durationMs: 18e6,
        accounts: 2,
        usedAccounts: 1.35,
        remainingAccounts: 0.65,
      },
      {
        provider: 'anthropic',
        window: '7 ngày',
        durationMs: 6048e5,
        accounts: 2,
        usedAccounts: 1.44,
        remainingAccounts: 0.56,
      },
      {
        provider: 'openai-codex',
        window: '5 giờ',
        durationMs: 18e6,
        accounts: 1,
        usedAccounts: 0.12,
        remainingAccounts: 0.88,
      },
    ],
  }),
  usageHistoryRequest: ({ days: span }) => ({
    type: 'usageHistory',
    generatedAt: ago(1),
    sinceAt: ago(span * DAY),
    days: span,
    entries: Array.from({ length: 48 }, (_, index) => ({
      recordedAt: ago((48 - index) * 210),
      provider: 'anthropic',
      accountKey: index % 2 ? 'a' : 'b',
      email: index % 2 ? 'chinh@example.com' : 'phu@example.com',
      limitId: '5h',
      label: '5 giờ',
      windowLabel: '5 giờ',
      usedFraction: ((index * 7) % 90) / 100,
      status: 'ok',
    })),
    clients: [
      {
        name: 'Board',
        metrics: [
          { key: '5h', value: 0.31 },
          { key: '7d', value: 0.42 },
        ],
      },
      {
        name: 'Terminal',
        metrics: [
          { key: '5h', value: 0.11 },
          { key: '7d', value: 0.21 },
        ],
      },
    ],
  }),
  usageStatsRequest: ({ range }) => ({
    type: 'usageStats',
    generatedAt: ago(1),
    range,
    sinceAt: ago(30 * DAY),
    lastActivityAt: ago(2),
    overall: totals(13_250, 275.4),
    byModel: MODELS.map(([model, provider, requests, cost]) => ({
      model,
      provider,
      totals: totals(requests, cost),
    })),
    byFolder: [
      ['V:/work/web', 5200, 121.2],
      ['V:/work/api', 4100, 88.9],
      ['V:/work/app', 2600, 44.8],
      ['V:/work/board', 1350, 20.5],
    ].map(([folder, requests, cost]) => ({ folder, totals: totals(requests, cost) })),
    byAgentType: [
      ['main', 9100, 212.4],
      ['explore', 2600, 31.5],
      ['reviewer', 1550, 31.5],
    ].map(([agentType, requests, cost]) => ({
      agentType,
      totalRequests: requests,
      totalInputTokens: requests * 1900,
      totalOutputTokens: requests * 640,
      totalCacheReadTokens: requests * 41_000,
      totalCacheWriteTokens: requests * 2100,
      totalCost: cost,
    })),
    timeSeries: days.map((day) => ({
      timestamp: ago(day * DAY),
      requests: wave(day, 640),
      errors: day % 9 ? 2 : 14,
      tokens: wave(day, 29e6),
      cost: wave(day, 14),
    })),
    modelPerformanceSeries: days.flatMap((day) =>
      MODELS.map(([model, provider], index) => ({
        timestamp: ago(day * DAY),
        model,
        provider,
        requests: wave(day + index, 160),
        avgTtft: 900 + index * 200,
        avgTokensPerSecond: 80 - index * 9,
      })),
    ),
    costSeries: days.flatMap((day) =>
      MODELS.map(([model, provider], index) => {
        const cost = wave(day + index, 7 - index * 2 + 1);
        return {
          timestamp: ago(day * DAY),
          model,
          provider,
          cost,
          costInput: cost * 0.2,
          costOutput: cost * 0.35,
          costCacheRead: cost * 0.3,
          costCacheWrite: cost * 0.15,
          requests: wave(day, 160),
          unpricedRequests: 0,
        };
      }),
    ),
  }),
  usageClaudeRequest: ({ days: span }) => ({
    type: 'usageClaude',
    generatedAt: ago(1),
    days: span,
    sinceAt: ago(span * DAY),
    complete: true,
    scannedBytes: 9e8,
    totalBytes: 9e8,
    lastActivityAt: ago(3),
    accounts: ['chinh@example.com', 'phu@example.com'].map((account, index) => ({
      account,
      sessions: 48 - index * 20,
      requests: 5200 - index * 2100,
      tokens: { input: 9.1e6, output: 3.4e6, cacheRead: 2.1e8, cacheWrite: 1.1e7 },
      daily: days.slice(-7).map((day) => ({
        day: ago(day * DAY).slice(0, 10),
        requests: wave(day, 700),
        tokens: {
          input: wave(day, 1.4e6),
          output: wave(day, 5e5),
          cacheRead: wave(day, 3e7),
          cacheWrite: wave(day, 2e6),
        },
      })),
    })),
  }),
};

const source = (tool, id) => ({
  id: `${tool}:${id}`,
  tool,
  location: `C:/home/.${tool}/skills/${id}`,
  contentHash: 'a1b2c3',
  lineCount: 120,
  ignored: false,
});
const skill = (id, description, tools, claudeMode, sizeBytes, extra = {}) => ({
  id,
  name: id,
  description,
  tools,
  claudeMode,
  sizeBytes,
  sources: tools.map((tool) => source(tool, id)),
  ...extra,
});
const role = (id, description, model, extra = {}) => ({
  id,
  name: id,
  source: 'user',
  description,
  model,
  effort: 'high',
  writesFiles: true,
  editable: true,
  enabled: true,
  overridden: false,
  ...extra,
});
const library = {
  storage: () => ({
    type: 'libraryStorageSearchResult',
    kind: 'workItems',
    results: found.workItems,
  }),
  skills: () => ({
    type: 'librarySkillsSnapshot',
    skills: [
      skill(
        'react-patterns',
        'Mẫu React 18 và 19: hook, biên máy chủ, biểu mẫu, truy cập',
        ['claude', 'omp'],
        'on',
        18_400,
      ),
      skill(
        'postgres-patterns',
        'Chỉ mục, khoá, RLS và truy vấn chậm',
        ['claude', 'agents'],
        'name-only',
        9200,
        { hasContentDifferences: true, preferredSource: 'claude' },
      ),
      skill(
        'git-worktree-lanes',
        'Mỗi việc một worktree, gộp và dọn',
        ['omp', 'claude', 'agy'],
        'on',
        14_100,
      ),
      skill('e2e-video', 'Dựng video hướng dẫn từ một lượt chạy thử', ['claude'], 'off', 6100, {
        plugin: 'video-tools',
      }),
      skill(
        'docker-patterns',
        'Compose cho máy phát triển, mạng và ổ đĩa',
        ['agents'],
        'user-invocable-only',
        11_800,
      ),
    ],
  }),
  mcp: () => ({
    type: 'libraryMcpSnapshot',
    servers: [
      {
        name: 'codegraph',
        tools: ['claude', 'omp'],
        transport: 'stdio',
        commandName: 'codegraph',
        status: 'connected',
      },
      {
        name: 'github',
        tools: ['claude'],
        transport: 'http',
        endpoint: 'https://mcp.example.com/github',
        status: 'unchecked',
      },
      {
        name: 'figma',
        tools: ['agy'],
        transport: 'sse',
        endpoint: 'https://mcp.example.com/figma',
        status: 'error',
      },
    ],
  }),
  accounts: () => ({
    type: 'libraryAccountsSnapshot',
    accounts: [
      {
        tool: 'claude',
        loggedIn: true,
        authMethod: 'oauth',
        subscriptionType: 'max',
        email: 'chinh@example.com',
        updatedAt: ago(20),
      },
      { tool: 'agy', loggedIn: false, reason: 'Chưa đăng nhập' },
      {
        tool: 'omp',
        loggedIn: true,
        modelCount: 41,
        providers: ['anthropic', 'openai', 'google'],
        updatedAt: ago(20),
        credentials: [
          { provider: 'anthropic', credentialType: 'oauth', disabled: false, updatedAt: ago(60) },
          {
            provider: 'openai',
            credentialType: 'oauth',
            disabled: false,
            updatedAt: ago(900),
            blockedUntilMs: now + 3_600_000,
          },
          {
            provider: 'google',
            credentialType: 'api_key',
            disabled: true,
            disabledCause: 'Khoá hết hạn',
            updatedAt: ago(9000),
          },
        ],
      },
    ],
  }),
  claudeRoles: () => ({
    type: 'libraryClaudeRolesSnapshot',
    roles: [
      role('reviewer', 'Đọc thay đổi và tìm lỗi trước khi gộp', 'sonnet', { writesFiles: false }),
      role('worker', 'Làm một phần việc trong worktree của mình', 'opus', { overridden: true }),
      role('explore', 'Tìm nhanh trong mã nguồn', 'haiku', {
        source: 'builtin',
        editable: false,
        writesFiles: false,
        effort: null,
      }),
      role('type-analyzer', 'Soát kiểu dữ liệu', 'inherit', {
        source: 'plugin',
        plugin: 'review-kit',
        enabled: false,
        writesFiles: false,
      }),
    ],
  }),
};
const found = {
  workItems: [
    ['Đổi ảnh bìa giải', 'done', 'web'],
    ['In lịch sân 3', 'done', 'app'],
    ['Gửi thư mời trọng tài', 'failed', 'api'],
  ].map(([title, status, repo], index) => ({
    id: `w${index}`,
    kind: 'workItems',
    title,
    status,
    repo,
    assignee: 'claude',
    timestamp: ago(4000 + index * 900),
    description: index === 2 ? 'Máy chủ thư từ chối' : undefined,
  })),
  sessions: [
    ['Sửa kéo thả lịch đấu', 'web', 14],
    ['Tối ưu truy vấn bảng điểm', 'api', 6],
  ].map(([title, repo, editedFileCount], index) => ({
    id: `se${index}`,
    kind: 'sessions',
    title,
    repo,
    cwd: `V:/work/${repo}`,
    assignee: 'omp',
    editedFileCount,
    timestamp: ago(800 + index * 700),
    transcriptPath: `C:/home/.omp/${index}.jsonl`,
  })),
  openViking: [
    ['Quy tắc ghép cặp nhánh thua', 0.83],
    ['Cách đo thời gian mở app', 0.71],
  ].map(([title, score], index) => ({
    id: `ov${index}`,
    kind: 'openViking',
    title,
    score,
    uri: `viking://resources/${index}`,
    description: 'Đội thua ở vòng một vào nhánh thua theo thứ tự hạt giống.',
  })),
  proofs: [
    ['lich-dau.png', 'image/png'],
    ['bang-diem.png', 'image/png'],
    ['bao-cao.xlsx', 'application/vnd.ms-excel'],
  ].map(([title, mediaType], index) => ({
    id: `p${index}`,
    kind: 'proofs',
    title,
    mediaType,
    proofUrl: `/api/library/proofs/p${index}`,
    timestamp: ago(500 + index * 60),
  })),
};

const worktree = (path, branch, ahead, behind, dirty, subject, extra = {}) => ({
  path,
  name: path.split('/').pop(),
  branch,
  head: 'a1b2c3d4e5',
  isMain: false,
  ahead,
  behind,
  dirtyCount: dirty,
  dirtyFiles: Array.from({ length: Math.min(dirty, 5) }, (_, index) => ({
    path: `src/schedule/${['drag', 'drop', 'grid', 'time', 'index'][index]}.ts`,
    status: index ? 'M' : '??',
  })),
  merged: ahead === 0,
  hasUpstream: true,
  unpushed: ahead,
  lastCommitSubject: subject,
  lastCommitAt: ago(80 + ahead * 30),
  sessionIds: [],
  ...extra,
});
const conflict = {
  file: 'src/schedule/drag.ts',
  hunks: [
    {
      line: 48,
      symbol: 'moveMatch',
      ours: ['const court = target.court;'],
      theirs: ['const court = pick(target);'],
    },
  ],
};
const ledgerSession = (sessionId, agentName, checkout, branch, extra = {}) => ({
  sessionId,
  agentKind: 'omp',
  agentName,
  parentId: null,
  open: true,
  live: true,
  state: 'running',
  cwd: checkout,
  repo: checkout.split('.')[0],
  checkout,
  branch,
  lastIntent: 'Sửa kéo thả trận qua sân khác',
  lastCallAt: ago(1),
  calls5m: 14,
  calls30m: 61,
  spamming: false,
  spamReason: null,
  pid: 4120,
  ...extra,
});
const ledgerView = () => ({
  generatedAt: ago(0),
  database: { state: 'ok' },
  repos: [
    {
      repo: 'V:/work/web',
      name: 'web',
      workspacePath: 'V:/work/web',
      worktrees: [
        worktree('V:/work/web', 'main', 0, 2, 0, 'Gộp màn lịch đấu', { isMain: true }),
        worktree('V:/work/web.keo-tha', 'feat/keo-tha', 4, 1, 5, 'Kéo trận qua sân khác', {
          sessionIds: ['n-1'],
        }),
        worktree('V:/work/web.in-phieu', 'feat/in-phieu', 2, 0, 1, 'In phiếu khổ A5', {
          sessionIds: ['n-2'],
        }),
        worktree('V:/work/web.mau-co', 'fix/mau-co', 1, 6, 0, 'Đổi màu cờ trạng thái'),
      ],
    },
    {
      repo: 'V:/work/api',
      name: 'api',
      workspacePath: 'V:/work/api',
      worktrees: [
        worktree('V:/work/api', 'main', 0, 0, 0, 'Bảng điểm nhanh hơn', { isMain: true }),
        worktree('V:/work/api.chi-muc', 'perf/chi-muc', 3, 0, 2, 'Thử chỉ mục ghép', {
          sessionIds: ['n-3'],
        }),
      ],
    },
  ],
  unscannedFolders: [{ path: 'V:/work/thu' }],
  sessions: [
    ledgerSession('n-1', 'Sửa kéo thả lịch đấu', 'V:/work/web.keo-tha', 'feat/keo-tha'),
    ledgerSession('n-2', 'In phiếu thi đấu', 'V:/work/web.in-phieu', 'feat/in-phieu', {
      agentKind: 'claude',
      spamming: true,
      spamReason: '42 lần gọi giống nhau trong 5 phút',
    }),
    ledgerSession('n-3', 'Tối ưu truy vấn', 'V:/work/api.chi-muc', 'perf/chi-muc', {
      live: false,
      state: 'idle',
    }),
  ],
  pending: [
    {
      checkout: 'V:/work/web.mau-co',
      sessionId: null,
      branch: 'fix/mau-co',
      dirty: 0,
      unpushed: 1,
      notInMain: 1,
      hasRemote: true,
      ts: ago(1400),
    },
  ],
  notices: [
    {
      id: 1,
      ts: ago(12),
      toSession: 'n-1',
      fromSession: 'n-2',
      relKey: 'src/schedule/drag.ts',
      content: 'Tôi đang sửa drag.ts, dòng 40 đến 60',
    },
  ],
  mainWrites: [
    {
      sessionId: 'n-3',
      ts: ago(40),
      tool: 'edit',
      path: 'V:/work/api/src/score.ts',
      intent: 'Đổi chỉ mục',
    },
  ],
  overlaps: [
    {
      repo: 'V:/work/web',
      state: 'done',
      startedAt: ago(9),
      finishedAt: ago(8),
      base: 'main',
      lanes: 3,
      complete: true,
      error: null,
      pending: [],
      pairs: [
        {
          a: 'V:/work/web.keo-tha',
          b: 'V:/work/web.in-phieu',
          aLabel: 'feat/keo-tha',
          bLabel: 'feat/in-phieu',
          conflicts: [conflict],
          auto: ['src/schedule/grid.ts'],
        },
      ],
      main: [{ lane: 'V:/work/web.mau-co', label: 'fix/mau-co', conflicts: [conflict] }],
    },
  ],
  mergeBlocks: [
    {
      repo: 'V:/work/web',
      branch: 'fix/mau-co',
      at: ago(300),
      briefPath: 'V:/work/web/.merge/mau-co.md',
      files: ['src/flags.ts'],
    },
  ],
  spamRule: { windowMinutes: 5, callsPerWindow: 40, sameIntentPerWindow: 8, lookbackMinutes: 30 },
});
const change = (id, summary, completedTasks, totalTasks, extra = {}) => ({
  repo: 'V:/work/web',
  repoName: 'web',
  worktree: 'V:/work/web.keo-tha',
  worktreeName: 'web.keo-tha',
  branch: 'feat/keo-tha',
  id,
  summary,
  completedTasks,
  totalTasks,
  progressPercent: totalTasks ? Math.round((completedTasks / totalTasks) * 100) : null,
  hasProposal: true,
  hasTasks: true,
  hasHandoff: false,
  ...extra,
});
const hunk = (header, lines) => ({ header, content: lines.join('\n') });
const diffFiles = [
  {
    path: 'src/schedule/drag.ts',
    status: 'modified',
    additions: 12,
    deletions: 4,
    author: 'Agent',
    hunks: [
      hunk('@@ -44,9 +44,14 @@ export function moveMatch', [
        ' export function moveMatch(match: Match, target: Slot) {',
        '-  const court = target.court;',
        '-  return { ...match, court };',
        '+  const court = target.court ?? match.court;',
        '+  if (busy(court, target.time)) return null;',
        '+  return { ...match, court, time: target.time };',
        ' }',
      ]),
    ],
  },
  {
    path: 'src/schedule/busy.ts',
    status: 'added',
    additions: 9,
    deletions: 0,
    author: 'Agent',
    hunks: [
      hunk('@@ -0,0 +1,4 @@', [
        '+export function busy(court: string, time: Date) {',
        '+  return taken.has(key(court, time));',
        '+}',
      ]),
    ],
  },
  {
    path: 'src/schedule/old-grid.ts',
    status: 'deleted',
    additions: 0,
    deletions: 31,
    author: 'Bạn',
    hunks: [hunk('@@ -1,3 +0,0 @@', ['-export const GRID = 12;', '-export const ROW = 48;'])],
  },
];
const ledger = {
  ledgerViewRequest: () => ({ type: 'ledgerSnapshot', view: ledgerView() }),
  ledgerOpenSpecRequest: () => ({
    type: 'ledgerOpenSpecSnapshot',
    changes: [
      change('keo-tha-lich', 'Kéo trận qua sân và giờ khác', 5, 8),
      change('in-phieu-a5', 'In phiếu thi đấu khổ A5', 3, 3, {
        hasHandoff: true,
        worktree: 'V:/work/web.in-phieu',
        worktreeName: 'web.in-phieu',
        branch: 'feat/in-phieu',
      }),
      change('chi-muc-bang-diem', 'Bảng điểm dưới 200 ms với 5.000 trận', 0, 6, {
        repo: 'V:/work/api',
        repoName: 'api',
        worktree: 'V:/work/api.chi-muc',
        worktreeName: 'api.chi-muc',
        branch: 'perf/chi-muc',
      }),
    ],
  }),
  ledgerOpenSpecFileRequest: ({ worktree: folder, changeId, file }) => ({
    type: 'ledgerOpenSpecFile',
    worktree: folder,
    changeId,
    file,
    ok: true,
    content:
      '# Kéo trận qua sân khác\n\n## Why\n\nBan tổ chức đổi sân bằng tay, mất 3 phút mỗi trận.\n\n- [x] 1.1 Kéo trong một sân\n- [ ] 1.2 Kéo qua sân khác',
  }),
  ledgerTimelineRequest: () => ({
    type: 'ledgerTimeline',
    timeline: {
      windowMinutes: 60,
      bucketSeconds: 300,
      startedAt: ago(60),
      endedAt: ago(0),
      truncated: false,
      lanes: [
        ['n-1', 'Sửa kéo thả lịch đấu'],
        ['n-2', 'In phiếu thi đấu'],
        ['n-3', 'Tối ưu truy vấn'],
      ].map(([sessionId, agentName], lane) => ({
        sessionId,
        agentKind: lane === 1 ? 'claude' : 'omp',
        agentName,
        repo: 'web',
        spamming: lane === 1,
        spamReason: null,
        total: 60 - lane * 12,
        buckets: Array.from({ length: 12 }, (_, index) => ({
          index,
          edit: (index + lane) % 4,
          bash: (index * 2 + lane) % 3,
          read: (index + 2) % 5,
          other: index % 2,
          intents: ['Sửa kéo thả'],
          files: ['src/schedule/drag.ts'],
        })),
      })),
      shared: [{ a: 'n-1', b: 'n-2', path: 'src/schedule/drag.ts', bucket: 7 }],
    },
  }),
  ledgerFileDiffRequest: ({ worktree: folder, path }) => ({
    type: 'ledgerFileDiff',
    ok: true,
    worktree: folder,
    path,
    truncated: false,
    diff: '@@ -44,3 +44,4 @@\n export function moveMatch() {\n-  return match;\n+  const court = target.court;\n+  return { ...match, court };\n }',
  }),
  ledgerFileHistoryRequest: ({ path }) => ({
    type: 'ledgerFileHistory',
    path,
    entries: [1, 9, 40].map((minutes, index) => ({
      ts: ago(minutes),
      sessionId: `n-${index + 1}`,
      agentKind: 'omp',
      agentName: 'Sửa kéo thả lịch đấu',
      branch: 'feat/keo-tha',
      checkout: 'V:/work/web.keo-tha',
      tool: 'edit',
      intent: 'Đổi cách tính sân',
    })),
  }),
  ledgerCoordinationRequest: () => ({
    type: 'ledgerCoordination',
    messages: [
      {
        id: 1,
        ts: ago(12),
        toSession: 'n-1',
        fromSession: 'n-2',
        relKey: 'src/schedule/drag.ts',
        content: 'Tôi đang sửa drag.ts, dòng 40 đến 60',
        delivered: 1,
        fromKind: 'claude',
        fromCwd: 'V:/work/web.in-phieu',
        toKind: 'omp',
        toCwd: 'V:/work/web.keo-tha',
      },
    ],
    handoffs: [
      {
        worktree: 'V:/work/web.in-phieu',
        branch: 'feat/in-phieu',
        path: 'V:/work/web.in-phieu/HANDOFF.md',
        modifiedAt: ago(200),
        goal: 'In phiếu khổ A5',
        status: 'Xong phần in, còn chỉnh lề',
        openQuestions: 'Có cần khổ A6?',
      },
    ],
  }),
  ledgerToolUsageRequest: () => ({
    type: 'ledgerToolUsage',
    ok: true,
    running: false,
    generatedAt: ago(90),
    days: 14,
    transcripts: { claude: 210, omp: 96 },
    reason: '',
    rows: [
      ['claude', 'builtin', 'Bash', 8200, 210],
      ['claude', 'builtin', 'Edit', 3100, 44],
      ['omp', 'mcp', 'codegraph', 640, 3],
      ['claude', 'skill', 'react-patterns', 61, 0],
    ].map(([cli, kind, name, calls, err]) => ({
      cli,
      kind,
      name,
      calls,
      ok: calls - err,
      err,
      sessions: 40,
      last: ago(20),
      topErrors: err ? [['Hết giờ', err]] : [],
    })),
    unusedSkills: { claude: ['e2e-video', 'docker-patterns'] },
    nameOnlyCandidates: ['e2e-video'],
    tokenUsage: {
      totalUnits: 100,
      rows: [
        ['main', 'Phiên chính', 0.71],
        ['subagent', 'reviewer', 0.18],
        ['skill', 'react-patterns', 0.11],
      ].map(([kind, name, share]) => ({
        kind,
        name,
        share,
        input: 1e6,
        cacheWrite: 2e6,
        cacheRead: 5e7,
        output: 1e6,
        messages: 900,
        units: share * 100,
        models: ['claude-opus-5-5'],
      })),
    },
  }),
};

const info = {
  cwd: 'V:/work/web',
  model: 'anthropic/claude-opus-5-5',
  thinking: 'high',
  collectedFrom: 'live',
  collectedAt: ago(1),
  tools: [
    ['read', 'builtin'],
    ['edit', 'builtin'],
    ['bash', 'builtin'],
    ['explore', 'mcp'],
  ].map(([name, from]) => ({
    name,
    source: from,
    active: true,
    ...(from === 'mcp' ? { mcpServer: 'codegraph' } : {}),
  })),
  skills: [
    { name: 'react-patterns', description: 'Mẫu React', used: true },
    { name: 'docker-patterns', used: false },
  ],
  toolUsage: [
    { name: 'read', count: 41 },
    { name: 'edit', count: 17 },
    { name: 'bash', count: 12 },
  ],
};
const entry = (path, kind, sizeBytes) => ({
  name: path.split('/').pop(),
  path,
  kind,
  ...(sizeBytes ? { sizeBytes } : {}),
  modifiedAt: ago(90),
});
const board = {
  companySessionInfoRequest: ({ sessionId }) => ({ type: 'companySessionInfo', sessionId, info }),
  herdrInfoRequest: ({ paneId }) => ({
    type: 'herdrInfo',
    paneId,
    info: { ...info, collectedFrom: 'herdr' },
  }),
  companyFileListRequest: ({ path }) => ({
    type: 'companyFileList',
    path,
    entries:
      path === '' || path === '.' || path === undefined
        ? [
            entry('src', 'directory'),
            entry('test', 'directory'),
            entry('package.json', 'file', 2100),
            entry('README.md', 'file', 5200),
          ]
        : [entry(`${path}/schedule`, 'directory'), entry(`${path}/drag.ts`, 'file', 3400)],
  }),
  companyFileReadRequest: ({ path }) => ({
    type: 'companyFileRead',
    content: {
      path,
      totalBytes: 96,
      offset: 0,
      encoding: 'utf8',
      truncated: false,
      text: '{\n  "name": "web",\n  "scripts": { "test": "vitest run" }\n}\n',
    },
  }),
  companyOmpSessionsRequest: () => ({
    type: 'companyOmpSessions',
    folder: 'V:/work/web',
    sessions: ['Sửa kéo thả lịch đấu', 'Rà lỗi thanh toán'].map((title, index) => ({
      file: `${index}.jsonl`,
      title,
      updatedAt: ago(400 + index * 800),
      sizeBytes: 420_000,
    })),
  }),
  projectDiffRequest: ({ checkout, scope, sha }) => ({
    type: 'projectDiff',
    checkout,
    scope,
    sha,
    files: diffFiles,
    truncated: false,
  }),
  projectSettingsRequest: ({ nodeId }) => ({
    type: 'projectSettings',
    ...(nodeId ? { nodeId } : {}),
    values: { engineLeader: 'claude', engineWorker: 'omp', maxParallel: 3, minFreeDiskGb: 10 },
    sources: {
      engineLeader: 'global',
      engineWorker: 'project',
      maxParallel: 'folder',
      minFreeDiskGb: 'global',
    },
  }),
  projectStoppedRequest: () => ({
    type: 'projectStoppedPage',
    ok: true,
    total: 3,
    items: ['Màn chọn sân', 'Dịch thông báo', 'Đo thời gian mở app'].map((name, index) => ({
      id: `old${index}`,
      kind: 'session',
      name,
      agentKind: index % 2 ? 'claude' : 'omp',
      sessionId: `old${index}`,
      state: 'stopped',
      path: 'V:/work/web',
      branch: 'main',
      stoppedAt: ago(1500 + index * 900),
      lastReply: 'Xong, đã chạy 38 test.',
      request: name,
    })),
  }),
  projectBranchCompareRequest: ({ repo, branchA, branchB }) => {
    const side = (branch) => ({
      branch,
      head: 'a1b2c3d',
      lastCommitAt: ago(90),
      lastCommitSubject: 'Kéo trận qua sân khác',
      dirtyFiles: [{ path: 'src/schedule/drag.ts', status: 'M' }],
    });
    const commit = (subject, index) => ({
      sha: `a1b2c3${index}`,
      subject,
      author: 'Agent',
      at: ago(100 + index * 40),
    });
    return {
      type: 'projectBranchCompare',
      repo,
      branchA,
      branchB,
      a: side(branchA),
      b: side(branchB),
      mergeBase: 'f0f0f0f',
      onlyA: ['Kéo trong một sân', 'Kéo qua sân khác'].map(commit),
      onlyB: ['In phiếu khổ A5'].map(commit),
      commitsTruncated: false,
      files: [
        { path: 'src/schedule/drag.ts', inA: true, inB: true, conflict: true },
        { path: 'src/print/a5.ts', inA: false, inB: true, conflict: false },
      ],
      mergeClean: false,
      conflicts: [
        {
          file: 'src/schedule/drag.ts',
          hunks: [
            {
              line: 48,
              ours: 'const court = target.court;',
              theirs: 'const court = pick(target);',
            },
          ],
        },
      ],
    };
  },
  projectMergePreviewRequest: ({ repo, branchA, branchB }) => ({
    type: 'projectMergePreviewResult',
    repo,
    branchA,
    branchB,
    clean: false,
    conflicts: ['src/schedule/drag.ts'],
  }),
  librarySnapshotRequest: ({ section }) => library[section]?.(),
  libraryStorageSearchRequest: ({ kind }) => ({
    type: 'libraryStorageSearchResult',
    kind,
    results: found[kind] ?? [],
  }),
  librarySkillPreviewRequest: ({ id, sourceId }) => ({
    type: 'librarySkillPreview',
    id,
    ...(sourceId ? { sourceId } : {}),
    content: '# React\n\nHook ở đầu hàm, không đặt trong điều kiện.\n',
    truncated: false,
  }),
  fleetHistoryRequest: ({ machine, session }) => ({
    type: 'fleetHistory',
    machine,
    session,
    truncated: false,
    text: '> In phiếu thi đấu khổ A5\nĐã sửa 3 file, đang chạy 12 test.',
  }),
  fleetDiffRequest: ({ machine, path }) => ({
    type: 'fleetDiff',
    machine,
    path,
    truncated: false,
    text: '@@ -1 +1 @@\n-const size = "A4";\n+const size = "A5";',
  }),
  fleetCommandHistoryRequest: () => ({
    type: 'fleetCommandHistory',
    commands: [
      {
        id: 'c1',
        machine: 'macmini',
        verb: 'run-tests',
        branch: 'cloud/in-phieu',
        state: 'success',
        createdAt: now - 9e5,
        finishedAt: now - 7e5,
        detail: '214 test xanh',
      },
      {
        id: 'c2',
        machine: 'macmini',
        verb: 'staging-sync',
        branch: 'cloud/do-toc-do',
        state: 'failed',
        createdAt: now - 3e6,
        finishedAt: now - 2.9e6,
        detail: 'Xung đột ở drag.ts',
      },
    ],
  }),
  fleetCleanupPlanRequest: () => ({
    type: 'fleetCleanupPlan',
    staging: [cleanup('feat/in-phieu', 'Đã xong, chưa lên staging')],
    junk: [cleanup('fix/mau-co', 'Đã gộp vào main')],
    kept: [cleanup('feat/keo-tha', 'Đang có agent làm')],
  }),
  shareListRequest: () => ({
    type: 'shareResult',
    ok: true,
    shares: [
      {
        token: 'demo',
        kind: 'company',
        label: 'Sửa kéo thả lịch đấu',
        createdAt: now - 6e5,
        expiresAt: now + 3e6,
      },
    ],
  }),
  ledgerCommandResult: () => undefined,
};
const cleanup = (branch, reason) => ({
  machine: 'macmini',
  repo: 'web',
  path: `/home/a/${branch}`,
  branch,
  dirty: 0,
  unpushed: 1,
  backedUp: true,
  prunable: false,
  idleDays: 3,
  reason,
});

export const guard = {
  machine: 'may-nay',
  scannedAt: ago(4),
  repos: [{ repo: 'V:/work/web', stashes: 1, worktrees: [] }],
  risks: [
    {
      level: 'red',
      kind: 'unpushed',
      repo: 'web',
      path: 'V:/work/web.keo-tha',
      detail: '4 commit chưa đẩy, chưa sao lưu',
    },
    {
      level: 'red',
      kind: 'dirty',
      repo: 'api',
      path: 'V:/work/api.chi-muc',
      detail: '2 file sửa dở từ 3 ngày trước',
    },
    { level: 'yellow', kind: 'stash', repo: 'web', path: 'V:/work/web', detail: '1 stash cũ' },
    {
      level: 'yellow',
      kind: 'prunable',
      repo: 'web',
      path: 'V:/work/web.mau-co',
      detail: 'Đã gộp, dọn được',
    },
  ],
};
const row = (text, assignee, extra = {}) => ({
  text,
  assignee,
  priority: 0,
  dependsOn: [],
  ...extra,
});
export const squadRuns = [
  {
    id: 'sq1',
    request: 'Cho ban tổ chức kéo trận qua sân và giờ khác',
    status: 'proposed',
    turns: 1,
    maxTurns: 6,
    progress: { done: 0, total: 3 },
    createdAt: ago(30),
    updatedAt: ago(3),
    history: [
      { at: ago(30), kind: 'request' },
      { at: ago(3), kind: 'proposal', message: 'Chia ba việc' },
    ],
    proposal: {
      id: 'pr1',
      turn: 1,
      note: 'Hai việc đầu chạy song song, việc ba chờ việc một.',
      status: 'pending',
      warnings: ['Việc 1 và 2 cùng sửa src/schedule'],
      createdAt: ago(3),
      rows: [
        row(
          'Tính sân trống theo giờ',
          { kind: 'claude' },
          {
            reason: 'Đụng truy vấn',
            acceptance: 'pnpm test busy',
            repo: 'api',
            role: 'worker',
            areas: ['src/schedule'],
          },
        ),
        row(
          'Kéo thả trên lưới',
          { kind: 'auto' },
          { repo: 'web', role: 'worker', areas: ['src/schedule', 'src/grid'] },
        ),
        row(
          'Kiểm lại cả luồng',
          { kind: 'claude' },
          { role: 'qa', dependsOn: [{ kind: 'row', row: 1 }] },
        ),
      ],
    },
  },
  {
    id: 'sq2',
    request: 'Bảng điểm dưới 200 ms',
    status: 'working',
    turns: 2,
    maxTurns: 6,
    progress: { done: 1, total: 3 },
    createdAt: ago(300),
    updatedAt: ago(5),
    history: [
      { at: ago(300), kind: 'request' },
      { at: ago(280), kind: 'approved' },
      { at: ago(5), kind: 'turn', message: 'Đang đo lại' },
    ],
  },
];
const TERMINAL = [
  '\x1b[38;5;209m●\x1b[0m Sửa kéo thả lịch đấu',
  '',
  '  Đọc \x1b[36msrc/schedule/drag.ts\x1b[0m và 6 file liên quan',
  '',
  '\x1b[32m✓\x1b[0m busy.test.ts \x1b[2m(9 test)\x1b[0m',
  '\x1b[32m✓\x1b[0m drag.test.ts \x1b[2m(31 test)\x1b[0m',
  '\x1b[31m✗\x1b[0m loser-bracket.test.ts \x1b[2m(12 đỏ)\x1b[0m',
  '',
  '  Đang chạy 214 test của bracket.service,',
  '  còn 12 test đỏ ở nhánh thua.',
  '',
  '\x1b[2m────────────────────────────────────────\x1b[0m',
  '> ',
].join('\r\n');
export const activity = [
  ['text', 'Tôi đọc cách lưới giữ vị trí trước khi sửa.'],
  ['tool', 'src/schedule/drag.ts', { toolName: 'read', ok: true }],
  ['command', 'pnpm vitest run busy', { exitCode: 0, ok: true }],
  ['tool', 'src/schedule/busy.ts', { toolName: 'edit', ok: true }],
  ['command', 'pnpm vitest run loser-bracket', { exitCode: 1, ok: false }],
  ['error', '12 test đỏ: thứ tự hạt giống sai'],
].map(([kind, text, extra], index) => ({
  seq: index + 2,
  at: ago(9 - index),
  kind,
  runEpoch: 1,
  text,
  ...extra,
}));

/** Sends the answer to `message`; false when this module knows none. */
export function answerPage(send, message) {
  if (message.type === 'terminalAttach') {
    const { requestId, sessionId, runEpoch, cols = 80, rows = 24 } = message;
    send({ type: 'terminalAttached', requestId, sessionId, runEpoch, leaseId: 'fake', cols, rows });
    send({
      type: 'terminalSnapshot',
      sessionId,
      runEpoch,
      seq: 1,
      data: Buffer.from(TERMINAL).toString('base64'),
    });
    return true;
  }
  if (message.type === 'herdrRead' || message.type === 'herdrWatch') {
    if (message.paneId === undefined) return true;
    const screen = { type: 'herdrScreen', paneId: message.paneId, text: TERMINAL, at: ago(0) };
    send(message.requestId === undefined ? screen : { ...screen, requestId: message.requestId });
    return true;
  }
  const reply = (usage[message.type] ?? ledger[message.type] ?? board[message.type])?.(message);
  if (reply === undefined) return false;
  send({ ...reply, requestId: message.requestId });
  return true;
}
