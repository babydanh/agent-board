/**
 * A made-up Board server: serves the built webview and answers its WebSocket with invented
 * projects, sessions and work, so the canvas can be looked at without an engine or an account.
 * usage: node fake-board.mjs <dist/webview> <port> [small|big]
 */
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';

import { WebSocketServer } from 'ws';

import { activity, answerPage, guard, squadRuns } from './fake-pages.mjs';

const [dist, port, size = 'big'] = process.argv.slice(2);
const now = Date.now();
const ago = (minutes) => new Date(now - minutes * 60_000).toISOString();

const PROJECTS = [
  'Giải đấu Web',
  'Giải đấu Backend',
  'Giải đấu App',
  'Agent Board',
  'Salesbot',
  'Trang giới thiệu',
  'Harness',
  'Báo cáo Lanta',
  'AI Check VAR',
  'Video 3D',
  'Kho ảnh',
  'Thử nghiệm',
].slice(0, size === 'small' ? 2 : 12);
const NAMES = [
  'Sửa kéo thả lịch đấu',
  'Tối ưu truy vấn bảng điểm',
  'Màn chọn sân',
  'Thêm khoá đăng nhập',
  'Rà lỗi thanh toán',
  'Viết test ghép cặp',
  'Gộp nhánh staging',
  'Dịch thông báo',
  'Đo thời gian mở app',
  'Dọn migration cũ',
  'Kiểm tra bảo mật',
  'Vẽ lại trang chủ',
  'Nối API vận chuyển',
  'Sửa tràn chữ iPhone',
  'Cập nhật thư viện',
];
const LIVE = [
  'Đang chạy 214 test của bracket.service, còn 12 test đỏ ở nhánh thua.',
  'Đã thấy nguyên nhân: khoá ngoại bị xoá trước khi ghép cặp. Đang sửa drizzle schema.',
  'Đọc src/schedule/drag.ts và 6 file liên quan',
  'pnpm lint xong, không lỗi. Chuyển sang viết test cho màn hẹp.',
  'Đang so hai cách đánh chỉ mục trên 1,2 triệu dòng.',
  'Bạn muốn giữ tên cột cũ hay đổi hẳn sang tên mới?',
];
const MODELS = ['claude-opus-5-5', 'claude-sonnet-5', 'gpt-6-luna', 'gemini-4-pro'];
const FOLDER = (i) =>
  `V:/work/${['web', 'api', 'app', 'board', 'salesbot', 'landing', 'harness', 'lanta', 'var', 'video3d', 'anh', 'thu'][i]}`;

const nodes = [];
const sessions = [];
const questions = [];
const herdr = [];
const sleeping = [];
const logs = [];
const workItems = [];
let n = 0;
PROJECTS.forEach((name, p) => {
  const project = `p${p}`;
  const folder = FOLDER(p);
  nodes.push({ id: project, kind: 'project', name });
  nodes.push({
    id: `f${p}`,
    parentId: project,
    kind: 'folder',
    name: folder.split('/').pop(),
    path: folder,
    branch: 'main',
  });
  // Uneven on purpose: some projects are busy, most are quiet, one is empty.
  const count = size === 'small' ? 4 : [9, 8, 7, 7, 6, 5, 5, 4, 4, 3, 2, 0][p];
  for (let i = 0; i < count; i += 1) {
    const key = n++;
    // Faces are coloured by session id, so the ids are as unlike each other as real ones.
    const uid = createHash('md5').update(String(key)).digest('hex').slice(0, 12);
    const title = NAMES[key % NAMES.length];
    const model = MODELS[key % MODELS.length];
    const live = i < (p < 4 ? 3 : p < 7 ? 1 : 0);
    const base = {
      id: `s${key}`,
      parentId: `f${p}`,
      kind: 'session',
      name: title,
      path: folder,
      branch: `feat/${key}`,
    };
    if (i % 3 === 0) {
      const status = !live
        ? key % 2
          ? 'parked'
          : 'idle'
        : key % 5 === 4
          ? 'waiting_input'
          : 'busy';
      const id = `c-${uid}`;
      const asking = live && (key === 9 || status === 'waiting_input');
      sessions.push({
        id,
        code: `PA-S${String(key).padStart(4, '0')}`,
        name: title,
        cwd: folder,
        role: i === 0 ? 'director' : 'worker',
        requestedModel: `anthropic/${model}:high`,
        runEpoch: 1,
        status: asking ? 'waiting_input' : status,
        lastUsedAt: ago(live ? 1 : 300 + key),
        ...(live && i === 0
          ? {
              insight: {
                observedAt: ago(1),
                planMode: 'none',
                subagents: ['Đọc mã nguồn', 'Viết test', 'Soát thay đổi']
                  .slice(0, 1 + (p % 3))
                  .map((task, s) => ({
                    id: `${id}-a${s}`,
                    agent: ['explore', 'task', 'reviewer'][s],
                    task,
                    tokens: 18_000 + s * 4000,
                    status: s === 0 ? 'running' : 'pending',
                    currentTool: s === 0 ? 'read' : undefined,
                    durationMs: 42_000,
                  })),
              },
            }
          : {}),
      });
      if (asking)
        questions.push({
          id: `q${key}`,
          sessionId: id,
          runEpoch: 1,
          kind: 'technical_choice',
          title: 'Tên cột',
          status: 'pending',
          questions: [
            {
              id: 'q',
              question: LIVE[5],
              options: [{ label: 'Giữ tên cũ' }, { label: 'Đổi tên mới' }],
              recommended: 0,
            },
          ],
          createdAt: ago(4),
        });
      nodes.push({
        ...base,
        engine: 'board',
        agentKind: 'omp',
        boardSessionId: id,
        sessionId: `n-${uid}`,
        state: status === 'busy' ? 'running' : 'idle',
      });
      if (live)
        logs.push({
          type: 'companySessionLog',
          sessionId: id,
          replay: true,
          entries: [
            ...activity,
            { seq: 99, at: ago(1), kind: 'text', runEpoch: 1, text: LIVE[key % 5] },
          ],
        });
    } else if (i % 3 === 1) {
      const paneId = `w${p}:p${key}`;
      herdr.push({
        paneId,
        name: `pane-${key}`,
        kind: key % 2 ? 'claude' : 'omp',
        status: live ? (key % 7 === 3 ? 'blocked' : 'working') : 'idle',
        cwd: folder,
        title,
        workspaceId: `w${p}`,
        workspaceLabel: name,
        branch: base.branch,
        workspacePath: folder,
        sessionId: `n-${uid}`,
      });
      nodes.push({
        ...base,
        engine: 'herdr',
        agentKind: key % 2 ? 'claude' : 'omp',
        herdrPaneId: paneId,
        sessionId: `n-${uid}`,
        state: live ? 'working' : 'idle',
        lastReply: LIVE[key % 5],
        progress: { done: 3, total: 7, current: 'Sửa bộ lọc' },
      });
    } else if (key % 2) {
      const paneId = `z${key}`;
      sleeping.push({
        paneId,
        title,
        sessionFile: `${folder}/.s/${key}.jsonl`,
        sleptAt: ago(200),
        cwd: folder,
        workspacePath: folder,
      });
      nodes.push({
        ...base,
        engine: 'herdr',
        agentKind: 'omp',
        herdrPaneId: paneId,
        sessionId: `n-${uid}`,
        state: 'sleeping',
      });
    } else
      nodes.push({
        ...base,
        agentKind: 'claude',
        sessionId: `n-${uid}`,
        state: live ? 'running' : 'idle',
        request: 'Sửa giúp phần này',
        lastReply: LIVE[key % 5],
      });
    if (live && i === 1)
      nodes.push({
        id: `s${key}-sub`,
        parentId: `f${p}`,
        kind: 'session',
        name: 'Tìm nơi gọi hàm',
        agentKind: 'sub',
        parentSessionId: `n-${uid}`,
        sessionId: `n-${uid}-sub`,
        state: 'running',
        path: folder,
        lastReply: 'Đã đọc 14 file, còn 3 nơi gọi.',
      });
  }
});
for (const [name, branch, additions, deletions] of [
  ['web', 'main', 0, 0],
  ['web.keo-tha', 'feat/keo-tha', 148, 36],
  ['web.in-phieu', 'feat/in-phieu', 22, 4],
])
  nodes.push({
    id: `c-${name}`,
    parentId: 'f0',
    kind: 'checkout',
    name,
    path: `V:/work/${name}`,
    branch,
    dirty: additions > 0,
    additions,
    deletions,
  });
const item = (sequence, text, status, assignee, extra = {}) => ({
  id: `wi${sequence}`,
  text,
  status,
  assignee,
  sequence,
  priority: 0,
  dependsOn: [],
  createdAt: ago(60),
  updatedAt: ago(5),
  history: [],
  ...extra,
});
workItems.push(
  item(1, 'Kéo thả trận qua sân khác', 'running', { kind: 'session', sessionId: sessions[0].id }),
  item(
    2,
    'Bảng điểm chậm khi 5.000 trận',
    'needs_input',
    { kind: 'herdr', paneId: herdr[0]?.paneId },
    { reason: 'Cần chọn cách đánh chỉ mục' },
  ),
  item(3, 'In phiếu thi đấu khổ A5', 'queued', { kind: 'auto' }),
  item(4, 'Đổi màu cờ trạng thái', 'review', { kind: 'claude' }),
  item(5, 'Xuất Excel danh sách đội', 'done', { kind: 'auto' }),
  ...['In lịch sân 3', 'Đổi ảnh bìa', 'Sửa lỗi chính tả'].map((text, i) =>
    item(7 + i, text, 'queued', { kind: 'auto' }),
  ),
  item(6, 'Gửi thư mời trọng tài', 'failed', { kind: 'agy' }, { reason: 'Máy chủ thư từ chối' }),
);
const roleProfiles = Object.fromEntries(
  ['director', 'advisor', 'worker', 'qa', 'judge', 'chat'].map((role) => [
    role,
    {
      role,
      requestedModel: 'anthropic/claude-opus-5-5:high',
      thinking: 'high',
      workflowFingerprint: 'x',
      toolsPolicy: 'omp',
    },
  ]),
);
const snapshot = {
  revision: 1,
  settings: {
    workspacePath: FOLDER(0),
    maxRetainedSessions: 10,
    maxLiveRunners: 4,
    maxConcurrentModelCalls: 4,
    maxWorkers: 4,
    idleParkSeconds: 120,
    roleProfiles,
    verificationProfiles: {},
  },
  prompts: [],
  contracts: [],
  tasks: [],
  sessions,
  questions,
  quotas: [],
};
const squad = {
  maxParallel: 3,
  maxSquadSessions: 4,
  minFreeRamGb: 2,
  autoJudge: true,
  autoApproveNext: false,
  compactSquad: false,
  engineLeader: 'claude',
  engineJudge: 'claude',
  engineWorker: 'omp',
  claudeModelLeader: 'opus',
  claudeModelJudge: 'sonnet',
  maxClaudeRuns: 2,
  maxAgyRuns: 1,
  claudeMaxTurns: 60,
  claudeMaxBudgetUsd: 5,
  claudePermission: 'auto',
  claudeAllowedTools: [],
  claudeWorkerMcp: [],
};
const fleet = {
  machines: [
    {
      agentId: 'macmini',
      receivedAt: now,
      state: 'online',
      sessionCount: 2,
      engines: ['claude', 'omp'],
      repos: [{ name: 'web', branch: 'main', ahead: 0, behind: 0, dirtyCount: 0 }],
      diskFreeGb: 120,
      guard: { ...guard, machine: 'macmini' },
      taskSlugs: ['in-phieu', 'do-toc-do'],
      tmuxSessions: [
        {
          name: 'web-in-phieu',
          attached: false,
          idleSeconds: 4,
          engine: 'claude',
          branch: 'cloud/in-phieu',
          cwd: '/home/a/web',
          recentRequests: ['In phiếu thi đấu khổ A5'],
        },
        {
          name: 'web-do-toc-do',
          attached: false,
          idleSeconds: 900,
          engine: 'omp',
          branch: 'cloud/do-toc-do',
          cwd: '/home/a/web',
          asking: true,
          question: 'Đo trên máy thật hay máy ảo?',
        },
      ],
    },
  ],
  overlaps: [],
  localGuard: guard,
};
const entries = MODELS.map((model) => ({
  id: `anthropic/${model}`,
  provider: 'anthropic',
  model,
  thinking: ['low', 'medium', 'high'],
  acceptsImages: true,
  credentialsConfigured: true,
}));

function answer(send, message) {
  const { type, requestId } = message;
  if (type === 'companySnapshotRequest') {
    send({ type: 'companySnapshot', requestId, snapshot, workspacePath: FOLDER(0) });
    send({
      type: 'companyWorkspaces',
      workspaces: PROJECTS.map((name, p) => ({
        path: FOLDER(p),
        name,
        active: p === 0,
        open: true,
        working: 0,
        waiting: 0,
      })),
    });
    send({ type: 'companyModelCatalog', requestId: 'catalog', entries });
    send({
      type: 'companyWorkItems',
      workspacePath: FOLDER(0),
      revision: 1,
      items: workItems,
      roles: [],
      settings: squad,
      claudeMcpServers: [],
      repos: ['web'],
      agents: [],
    });
    send({ type: 'companySquad', workspacePath: FOLDER(0), revision: 1, runs: squadRuns });
    send({ type: 'herdrAgents', available: true, agents: herdr, sleeping });
    logs.forEach(send);
  } else if (type === 'companyModelCatalogRequest')
    send({ type: 'companyModelCatalog', requestId, entries });
  else if (type === 'projectTreeRequest') send({ type: 'projectTreeSnapshot', requestId, nodes });
  else if (type === 'fleetRequest') send({ type: 'fleetSnapshot', requestId, ...fleet });
  else if (answerPage(send, message)) return;
  else if (type.startsWith('ledger')) send({ type: 'ledgerCommandResult', requestId, ok: true });
  else if (type.startsWith('fleet')) send({ type: 'fleetCommandResult', requestId, ok: true });
  else if (type.startsWith('company')) send({ type: 'companyCommandResult', requestId, ok: true });
}

const TYPES = {
  '.html': 'text/html',
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.json': 'application/json',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.woff2': 'font/woff2',
};
const root = path.resolve(dist);
const server = http.createServer((request, response) => {
  const name = path.resolve(
    root,
    '.' + decodeURIComponent(new URL(request.url, 'http://x').pathname),
  );
  if (!name.startsWith(root) || !fs.existsSync(name) || !fs.statSync(name).isFile())
    return response.writeHead(404).end();
  response.writeHead(200, {
    'content-type': TYPES[path.extname(name)] ?? 'application/octet-stream',
  });
  fs.createReadStream(name).pipe(response);
});
const job = (id, title, state, tail, extra = {}) => ({
  id,
  title,
  state,
  tail: [tail],
  after: [],
  startedAt: now - 90_000,
  ...extra,
});
const orchestras = [
  {
    id: 'hoa-mi',
    name: 'Hoạ Mi',
    folder: FOLDER(0),
    look: 0,
    state: 'running',
    jobs: [
      job('j1', 'Sửa bộ chọn sân', 'run', 'Đang chạy 12 test màn lịch'),
      job('j2', 'Đổi kiểu dữ liệu giờ', 'ask', '', {
        ask: {
          id: 'a1',
          kind: 'permission',
          text: 'Chạy lệnh này?',
          detail: 'pnpm db:generate',
          options: [
            { value: 'yes', label: 'Cho chạy' },
            { value: 'no', label: 'Không' },
          ],
          multi: false,
        },
      }),
      job('j3', 'Viết ghi chú phát hành', 'wait', '', { after: ['j1'] }),
    ],
    chat: [
      { id: '1', at: now, kind: 'user', text: 'Cho kéo trận qua sân khác giờ' },
      {
        id: '2',
        at: now,
        kind: 'text',
        text: 'Tôi chia làm ba việc, hai việc đầu chạy song song.',
      },
      { id: '3', at: now, kind: 'job', jobId: 'j1' },
      { id: '4', at: now, kind: 'job', jobId: 'j2' },
      { id: '5', at: now, kind: 'job', jobId: 'j3' },
    ],
  },
  { id: 'cu-meo', name: 'Cú Mèo', folder: FOLDER(4), look: 1, state: 'idle', jobs: [], chat: [] },
];
const CONDUCTOR_REPLIES = {
  'engines.list': {
    engines: [
      { id: 'claude', name: 'Claude Code', installed: true },
      { id: 'omp', name: 'omp', installed: true },
    ],
  },
  'accounts.list': {
    accounts: [
      { id: 'a1', name: 'chinh@example.com', engine: 'claude', state: 'ready', standard: true },
      { id: 'a2', name: 'phu@example.com', engine: 'claude', state: 'limited', standard: false },
    ],
  },
  'terminal.list': { terminals: [{ terminalId: 't1', title: 'web' }] },
  'sessions.list': { items: [] },
  'library.list': {
    items: ['ponytail', 'code-nav'].map((name, at) => ({
      itemId: name,
      kind: 'skill',
      name,
      description: at ? 'Tìm mã trước khi sửa' : 'Làm ít nhất có thể',
      source: 'user',
    })),
  },
};
const boardSockets = new WebSocketServer({ noServer: true }).on('connection', (socket) => {
  socket.on('message', (raw) =>
    answer((message) => socket.send(JSON.stringify(message)), JSON.parse(String(raw))),
  );
});
const conductorSockets = new WebSocketServer({ noServer: true }).on('connection', (socket) => {
  socket.send(JSON.stringify({ type: 'snapshot', orchestras }));
  socket.on('message', (raw) => {
    const { commandId, type } = JSON.parse(String(raw));
    const data = CONDUCTOR_REPLIES[type];
    socket.send(
      JSON.stringify(data ? { type: 'reply', commandId, data } : { type: 'ack', commandId }),
    );
  });
});
server.on('upgrade', (request, socket, head) => {
  const { pathname } = new URL(request.url, 'http://x');
  const sockets = { '/ws': boardSockets, '/ws/orchestra': conductorSockets }[pathname];
  if (sockets === undefined) return socket.destroy();
  sockets.handleUpgrade(request, socket, head, (ws) => sockets.emit('connection', ws));
});
server.listen(Number(port), '127.0.0.1', () =>
  console.log('ready', nodes.filter((node) => node.kind === 'session').length),
);
