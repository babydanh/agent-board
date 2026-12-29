// The open desk through the real program and the installed Claude Code, against the mock API of
// openspec/changes/orchestra-app/tools: nothing leaves this computer and nobody's sessions are read.
//
//   node scripts/open-desk-mock.mjs <pixel-agents> <folder of the page> [--stay]
//
// Three projects with six workers of which four ask, one page, one choice written as text and a
// message to every conductor. All must answer, the desk must hold all of it, and a restart must
// lose nothing. Exit 0 when it is so. With --stay it serves the full desk instead, to look at.
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const [exe, page, stay] = process.argv.slice(2);
const tools = fileURLToPath(
  new URL('../openspec/changes/orchestra-app/tools/mock_api.py', import.meta.url),
);
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'open-desk-'));
const home = path.join(root, 'home');
fs.mkdirSync(home);
const children = new Set();
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

function check(what, ok, seen) {
  if (!ok) throw new Error(`${what}: ${JSON.stringify(seen)?.slice(0, 1500)}`);
  console.log('ok', what);
}

async function until(what, read, seconds = 90) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(200)) {
    const found = await read();
    if (found) return found;
  }
  throw new Error(`no ${what}`);
}

const freePort = () =>
  new Promise((done) => {
    const server = net.createServer().listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      server.close(() => done(port));
    });
  });

function project(name) {
  const folder = path.join(root, name);
  fs.mkdirSync(path.join(folder, '.lavish'), { recursive: true });
  fs.writeFileSync(path.join(folder, 'a.txt'), 'hello\n');
  fs.writeFileSync(path.join(folder, '.gitignore'), '.claude/\n.lavish/\n');
  const git = (...args) => execFileSync('git', ['-C', folder, ...args], { stdio: 'pipe' });
  git('init', '-q', '-b', 'main');
  git('add', '.');
  git('-c', 'user.name=t', '-c', 'user.email=t@example.invalid', 'commit', '-qm', 'start');
  return folder;
}

const apiPort = await freePort();
const env = Object.fromEntries(
  Object.entries(process.env).filter(([name]) => !/^(ANTHROPIC|CLAUDE|AI_AGENT)/.test(name)),
);
Object.assign(env, {
  HOME: home,
  USERPROFILE: home,
  CLAUDE_CONFIG_DIR: path.join(home, '.claude'),
  ANTHROPIC_BASE_URL: `http://127.0.0.1:${apiPort}`,
  ANTHROPIC_API_KEY: 'dummy-for-mock',
  CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: '1',
  // The page's folder is told from the place of this file, which need not be there.
  PIXEL_AGENTS_CLI_JS: path.join(path.dirname(path.resolve(page)), 'cli.js'),
});

function run(file, args, options) {
  const child = spawn(file, args, { env, ...options });
  children.add(child);
  child.on('exit', () => children.delete(child));
  return child;
}

/** The app, and a socket to it as the page has one. */
async function open() {
  const app = run(exe, ['orchestra', '--port', '0', '--home', home], {
    stdio: ['ignore', 'pipe', 'inherit'],
  });
  const url = await new Promise((done, failed) => {
    app.stdout.once('data', (bytes) => done(String(bytes).trim()));
    app.once('exit', (code) => failed(new Error(`the app ended with ${code}`)));
  });
  const { host, search } = new URL(url);
  const socket = new WebSocket(`ws://${host}/ws/orchestra${search}`);
  const people = new Map();
  const answers = new Map();
  const state = { items: [], url, host, app, people };
  let count = 0;
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (message.type === 'snapshot') message.orchestras.forEach((one) => people.set(one.id, one));
    if (message.type === 'update') people.set(message.orchestra.id, message.orchestra);
    if (message.type === 'removed') people.delete(message.id);
    if (message.type === 'push') state.items = message.data.items;
    answers.get(message.commandId)?.(message);
  };
  await new Promise((done, failed) => {
    socket.onopen = done;
    socket.onerror = failed;
  });
  state.ask = async (command) => {
    const commandId = `c${++count}`;
    const answer = new Promise((done) => answers.set(commandId, done));
    socket.send(JSON.stringify({ ...command, commandId }));
    const got = await answer;
    if (got.type === 'refused') throw new Error(`${command.type}: ${got.message}`);
    return got.data;
  };
  socket.send(JSON.stringify({ type: 'open', topic: 'desk', params: {}, commandId: 'desk' }));
  state.close = async () => {
    socket.close();
    app.kill('SIGTERM');
    if (app.exitCode === null) await new Promise((done) => app.once('exit', done));
  };
  return state;
}

/** What the mock answers, one inner list for each call of the model. */
const script = (words, ...steps) =>
  `${words}\nSCRIPT:${Buffer.from(JSON.stringify(steps)).toString('base64')}`;
const question = (text) => [
  'AskUserQuestion',
  {
    questions: [
      {
        question: text,
        header: 'Chọn',
        multiSelect: false,
        options: [
          { label: 'Cách một (đề xuất)', description: 'Ít việc hơn, giữ giao diện cũ' },
          { label: 'Cách hai', description: 'Đẹp hơn, thêm nửa ngày' },
        ],
      },
    ],
  },
];
const bash = (command) => ['Bash', { command, description: 'look' }];
const saidLast = (one) => one.chat.filter((item) => item.kind === 'text').at(-1)?.text ?? '';
const texts = (items) => items.map((item) => `${item.kind} ${item.text}`).sort();

async function main() {
  run('python3', [tools, String(apiPort), path.join(root, 'seen.jsonl')], { stdio: 'ignore' });
  await sleep(800);
  const names = ['Bán hàng', 'Giải đấu', 'Trang web'];
  const folders = ['shop', 'cup', 'site'].map(project);
  let app = await open();
  for (const [i, name] of names.entries())
    await app.ask({ type: 'create', name, folder: folders[i] });
  const byName = (name) => [...app.people.values()].find((one) => one.name === name);
  const projects = await until('projects', () => {
    const found = names.map(byName);
    return found.every((one) => one?.parent) && found;
  });
  const crew = ['Giỏ hàng', 'Kho', 'Bốc thăm', 'Lịch', 'Trang chủ', 'Bài viết'];
  for (const [i, name] of crew.entries())
    await app.ask({ type: 'hire', id: projects[Math.floor(i / 2)].id, name });
  const workers = await until('workers', () => {
    const found = crew.map(byName);
    return found.every(Boolean) && found;
  });
  // Four ask and stand still, two finish.
  const asks = [0, 1, 2, 4];
  for (const [i, worker] of workers.entries()) {
    const look = [bash(`echo dang xem ${worker.id} && ls`)];
    const then = asks.includes(i) ? [question(`${crew[i]}: làm theo cách nào?`)] : ['Đã xong.'];
    await app.ask({ type: 'send', id: worker.id, text: script(`Làm phần ${crew[i]}`, look, then) });
  }
  await until('four questions', () => app.items.length === 4);
  check('four workers wait for the user', true);

  // While they wait, every conductor is spoken to.
  fs.writeFileSync(
    path.join(folders[0], '.lavish', 'hai-ban.html'),
    '<!doctype html><meta charset="utf-8"><body style="background:black;color:white;font:18px sans-serif">' +
      '<h1>Hai bản giỏ hàng</h1><p>Bản một gọn. Bản hai có ảnh lớn.</p>',
  );
  const block = {
    file: 'hai-ban.html',
    title: 'Hai bản giỏ hàng',
    question: 'Lấy bản nào?',
  };
  const head = [...app.people.values()].find((one) => one.role === 'lead');
  const words = {
    [projects[0].id]: `Đã vẽ hai bản.\n\`\`\`lavish\n${JSON.stringify(block)}\n\`\`\``,
    [projects[1].id]:
      'Có hai hướng cho lịch.\nBạn chọn hướng nào?\nA. Xếp theo sân\nB. Xếp theo giờ',
    [projects[2].id]: 'Trang web ổn, đang chờ Trang chủ.',
    [head.id]: 'Cả ba dự án đang chạy.',
  };
  for (const [id, text] of Object.entries(words))
    await app.ask({ type: 'send', id, text: script('Tới đâu rồi?', [text]) });
  await until('an answer of every conductor', () =>
    Object.entries(words).every(([id, text]) =>
      saidLast(app.people.get(id)).startsWith(text.split('\n')[0]),
    ),
  );
  check('every conductor answers while workers wait', true);
  await until('the whole desk', () => app.items.length === 6);
  const kinds = app.items.map((item) => item.kind).sort();
  check(
    'the desk holds all six',
    kinds.join() === 'choice,page,question,question,question,question',
    kinds,
  );
  const shown = await fetch(
    `http://${app.host}${app.items.find((item) => item.kind === 'page').page.url}`,
  );
  check(
    'the page is shown shut in',
    shown.ok && shown.headers.get('content-security-policy').startsWith('sandbox allow-scripts;'),
    shown.status,
  );
  const trace = await app.ask({ type: 'trace.list', params: {} });
  check('every command left a trace', trace.items.length >= 6, trace);

  if (stay) {
    fs.writeFileSync(path.join(root, 'url'), app.url, { mode: 0o600 });
    console.log('serving; its address is in', path.join(root, 'url'));
    await new Promise((done) => process.once('SIGTERM', done).once('SIGINT', done));
    return app.close();
  }

  const before = texts(app.items);
  await app.close();
  app = await open();
  await until('the desk after a restart', () => app.items.length === 6);
  check('a restart loses nothing', texts(app.items).join() === before.join(), app.items);

  for (const item of [...app.items]) {
    const value = item.options[0]?.value ?? 'Bản một';
    await app.ask({ type: 'desk.answer', params: { id: item.id, values: [value] } });
  }
  await until('an empty desk', () => app.items.length === 0);
  await until('rest', () => [...app.people.values()].every((one) => one.state === 'idle'));
  check('answered, everybody goes on and comes to rest', true);
  await app.close();
}

let code = 0;
try {
  await main();
} catch (error) {
  console.error(error);
  code = 1;
}
for (const child of children) child.kill('SIGKILL');
await sleep(500);
fs.rmSync(root, { recursive: true, force: true });
process.exit(code);
