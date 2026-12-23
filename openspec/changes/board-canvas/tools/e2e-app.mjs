/**
 * The built app on a temporary home with two made-up projects: every entry of the rail, the session
 * panel, the memory it takes. Never the user's home, ports or accounts: build it first under another
 * name (TAURI_CONFIG: identifier com.pixel-agents.orchestra-trial, a window with
 * additionalBrowserArgs --remote-debugging-port=9477).
 * usage: node e2e-app.mjs <app exe> <mock_api.py> <out dir>
 */
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const [exe, mock, out] = process.argv.slice(2);
const repository = path.join(path.dirname(fileURLToPath(import.meta.url)), '../../../..');
const DEBUG_PORT = 9477;
const API_PORT = 9478;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
fs.mkdirSync(out, { recursive: true });
const root = fs.mkdtempSync(path.join(out, 'run-'));
const home = path.join(root, 'home');
const board = path.join(home, '.pixel-agents');
fs.mkdirSync(board, { recursive: true });
fs.mkdirSync(path.join(root, 'no-guard'));

const project = (id, name) => {
  const folder = path.join(root, id);
  fs.mkdirSync(folder);
  const git = (...args) => execFileSync('git', ['-C', folder, ...args], { stdio: 'pipe' });
  git('init', '-q', '-b', 'main');
  fs.writeFileSync(
    path.join(folder, 'package.json'),
    JSON.stringify({ name: id, version: '1.0.0' }),
  );
  git('add', '.');
  git('-c', 'user.name=t', '-c', 'user.email=t@example.invalid', 'commit', '-qm', 'first');
  fs.writeFileSync(path.join(folder, 'notes.txt'), 'not committed\n');
  const children = [{ id: id + '-folder', type: 'folder', path: folder, name }];
  return { id, name, color: 'blue', order: 0, children };
};
const projects = [project('shop', 'Cửa hàng'), project('blog', 'Trang tin')];
fs.writeFileSync(path.join(board, 'projects.json'), JSON.stringify({ version: 1, projects }));

const env = {
  ...process.env,
  USERPROFILE: home,
  HOME: home,
  APPDATA: path.join(home, 'AppData/Roaming'),
  LOCALAPPDATA: path.join(home, 'AppData/Local'),
  XDG_CONFIG_HOME: path.join(home, '.config'),
  CLAUDE_CONFIG_DIR: path.join(home, '.claude'),
  ANTHROPIC_BASE_URL: 'http://127.0.0.1:' + API_PORT,
  ANTHROPIC_API_KEY: 'dummy-for-mock',
  OMP_CLI_ENTRY: path.join(repository, 'e2e/fixtures/mock-omp-company.cjs'),
  BUN: process.execPath,
  HERDR_SOCKET_PATH: '\\\\.\\pipe\\no-herdr-trial',
  PIXEL_AGENTS_GIT_GUARD_ROOTS: path.join(root, 'no-guard'),
  WEBVIEW2_USER_DATA_FOLDER: path.join(root, 'webview'),
};
for (const name of Object.keys(env))
  if (
    /^(ANTHROPIC_AUTH_TOKEN|CLAUDE_CODE_\w+|CLAUDECODE|HERDR_(?!SOCKET_PATH)\w+|GROQ_API_KEY|PI_\w+|PIXEL_AGENTS_INSTABOX|PIXEL_AGENTS_CLI_JS)$/.test(
      name,
    )
  )
    delete env[name];

const powershell = (command) =>
  execFileSync('powershell', ['-NoProfile', '-Command', command], { encoding: 'utf8' });
const start = () => spawn(exe, [], { env, stdio: 'ignore' });
const api = spawn('python', [mock, String(API_PORT), path.join(root, 'seen.jsonl')], {
  stdio: 'ignore',
});
let app = start();
let socket;
let id = 0;
const waiting = new Map();
const cdp = (method, params = {}) =>
  new Promise((resolve) => {
    waiting.set(++id, resolve);
    socket.send(JSON.stringify({ id, method, params }));
  });
const errors = [];
async function attach() {
  for (let i = 0; i < 80; i += 1) {
    await sleep(500);
    const pages = await fetch(`http://127.0.0.1:${DEBUG_PORT}/json`)
      .then((answer) => answer.json())
      .catch(() => []);
    const page = pages.find((entry) => entry.type === 'page' && entry.url.startsWith('http://127'));
    if (!page) continue;
    socket = new WebSocket(page.webSocketDebuggerUrl);
    await new Promise((resolve) => (socket.onopen = resolve));
    socket.onmessage = ({ data }) => {
      const message = JSON.parse(data);
      waiting.get(message.id)?.(message.result ?? message);
      waiting.delete(message.id);
      const { method, params } = message;
      const bad =
        method === 'Runtime.exceptionThrown' ||
        (method === 'Log.entryAdded' && params.entry.level === 'error');
      if (bad)
        errors.push(
          JSON.stringify(params)
            .replace(/token=[\w-]+/g, 'token=…')
            .slice(0, 400),
        );
    };
    await cdp('Runtime.enable');
    await cdp('Log.enable');
    return;
  }
  throw new Error('no page');
}
const js = async (expression) => {
  const params = { expression, awaitPromise: true, returnByValue: true };
  const { result, exceptionDetails } = await cdp('Runtime.evaluate', params);
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description?.slice(0, 300));
  return result.value;
};
const shot = async (name) => {
  const { data } = await cdp('Page.captureScreenshot', { format: 'png' });
  fs.writeFileSync(path.join(out, name + '.png'), Buffer.from(data, 'base64'));
};
const until = async (label, expression, seconds = 40) => {
  for (let i = 0; i < seconds * 4; i += 1) {
    if (await js(expression)) return console.log('ok', label);
    await sleep(250);
  }
  await shot('fail');
  throw new Error(label + ': ' + (await js('document.body.innerText.slice(0,600)')));
};
const press = (selector) =>
  js(`(document.querySelector(${JSON.stringify(selector)}).click(), true)`);
const boards = () =>
  fs.readdirSync(path.join(board, 'servers')).filter((name) => name.endsWith('.json'));
const memory = (label) => {
  const engine = JSON.parse(fs.readFileSync(path.join(board, 'orchestra-board.json'), 'utf8')).pid;
  const tree = powershell(
    `$a=Get-CimInstance Win32_Process|select ProcessId,ParentProcessId,Name;$k=@(${app.pid});do{$n=$k.Count;$k+=@($a|?{$k -contains $_.ParentProcessId -and $k -notcontains $_.ProcessId}|%{$_.ProcessId})}while($k.Count -gt $n);$k+=${engine};$k|select -Unique|%{$p=Get-Process -Id $_ -EA 0;if($p){"$($p.Name) $([math]::Round($p.PrivateMemorySize64/1MB))"}}`,
  );
  const sum = {};
  for (const line of tree.trim().split(/\r?\n/)) {
    const [name, size] = line.split(' ');
    sum[name] = (sum[name] ?? 0) + Number(size);
  }
  console.log('MEMORY MB', label, JSON.stringify(sum));
};
let engine;
let code = 0;
try {
  const began = Date.now();
  await attach();
  await until(
    'both projects without a press',
    'document.querySelectorAll(".cv-group").length === 2',
  );
  console.log('first projects after ms', Date.now() - began);
  engine = JSON.parse(fs.readFileSync(path.join(board, 'orchestra-board.json'), 'utf8')).pid;
  await shot('app-canvas');
  const rail = await js(
    '[...document.querySelectorAll(".cv-rail button")].map((b) => b.getAttribute("aria-label"))',
  );
  console.log('rail', JSON.stringify(rail));
  for (const [index, label] of rail.entries()) {
    await js(`(document.querySelectorAll(".cv-rail button")[${index}].click(), true)`);
    await sleep(1500);
    await shot('app-rail-' + String(index + 1).padStart(2, '0'));
    const text = await js(
      '(document.querySelector("[role=dialog]") ?? document.querySelector(".cv-main")).innerText.slice(0,90)',
    );
    console.log('open', label, JSON.stringify(text));
    await js('document.activeElement?.blur()');
    for (const type of ['keyDown', 'keyUp'])
      await cdp('Input.dispatchKeyEvent', {
        type,
        key: 'Escape',
        code: 'Escape',
        windowsVirtualKeyCode: 27,
      });
    await sleep(300);
  }
  memory('after every page');
  const extra = process.env.STEPS && JSON.parse(fs.readFileSync(process.env.STEPS, 'utf8'));
  for (const step of extra ?? []) {
    if (step.text) await cdp('Input.insertText', { text: step.text });
    if (step.js) console.log(step.shot ?? 'js', JSON.stringify(await js(step.js)));
    await sleep(step.wait ?? 800);
    if (step.shot) await shot(step.shot);
  }
  if (boards().length !== 1) throw new Error('boards: ' + boards().length);
  // The app is gone, the Board is not; the next start finds the same one.
  app.kill();
  await sleep(1500);
  app = start();
  await attach();
  await until(
    'the same Board after a restart',
    'document.querySelectorAll(".cv-group").length === 2',
  );
  const now = JSON.parse(fs.readFileSync(path.join(board, 'orchestra-board.json'), 'utf8')).pid;
  if (now !== engine || boards().length !== 1) throw new Error('a second Board was started');
  await shot('app-again');
} catch (error) {
  code = 1;
  console.log('FAIL', error.message);
}
console.log('page errors', errors.length, errors.slice(0, 12).join('\n'));
app.kill();
api.kill();
const note = path.join(board, 'orchestra-board.json');
if (fs.existsSync(note)) process.kill(JSON.parse(fs.readFileSync(note, 'utf8')).pid);
process.exit(code);
