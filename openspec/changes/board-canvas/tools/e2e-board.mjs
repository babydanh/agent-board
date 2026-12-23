/**
 * The canvas on the Rust engine as the app serves it (conductors, relay, Board engine): a temporary
 * home with two made-up projects, a free port, a scripted omp, and headless Edge. It presses every entry of the rail, starts a session, opens its
 * panel, and measures the engine. No window is opened and the desktop app is never started, so what
 * only the real window can show is not covered here.
 * usage: node e2e-board.mjs <canvas_e2e test exe> <out dir>
 * The exe is built by `cargo test -p pa-cli --test canvas_e2e --no-run`; dist/webview must be built.
 */
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { openEdge, sleep } from './edge.mjs';

const [exe, out] = process.argv.slice(2);
const repository = path.join(path.dirname(fileURLToPath(import.meta.url)), '../../../..');
fs.mkdirSync(out, { recursive: true });
const root = fs.mkdtempSync(path.join(out, 'run-'));
const home = path.join(root, 'home');
const board = path.join(home, '.pixel-agents');
fs.mkdirSync(board, { recursive: true });
fs.mkdirSync(path.join(root, 'no-guard'));

const git = (folder, ...args) =>
  execFileSync('git', ['-C', folder, ...args], { stdio: 'pipe', windowsHide: true });
const project = (id, name) => {
  const folder = path.join(root, id);
  fs.mkdirSync(folder);
  git(folder, 'init', '-q', '-b', 'main');
  const about = JSON.stringify({ name: id, version: '1.0.0' });
  fs.writeFileSync(path.join(folder, 'package.json'), about);
  git(folder, 'add', '.');
  const author = ['-c', 'user.name=t', '-c', 'user.email=t@example.invalid'];
  git(folder, ...author, 'commit', '-qm', 'first');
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
  // Nothing listens there: no account and no network is ever used.
  ANTHROPIC_BASE_URL: 'http://127.0.0.1:9',
  ANTHROPIC_API_KEY: 'not-a-key',
  OMP_CLI_ENTRY: path.join(repository, 'e2e/fixtures/mock-omp-company.cjs'),
  BUN: process.execPath,
  HERDR_SOCKET_PATH: '\\\\.\\pipe\\no-herdr-trial',
  PIXEL_AGENTS_GIT_GUARD_ROOTS: path.join(root, 'no-guard'),
  PIXEL_AGENTS_CLI_JS: path.join(repository, 'dist/cli.js'),
};
const OWN =
  /^(ANTHROPIC_AUTH_TOKEN|CLAUDE_CODE_\w+|CLAUDECODE|HERDR_(?!SOCKET_PATH)\w+|GROQ_API_KEY|PI_\w+|PIXEL_AGENTS_INSTABOX)$/;
for (const name of Object.keys(env)) if (OWN.test(name)) delete env[name];
// No agent program of this computer may be found, whatever the engine looks for.
const AGENTS = ['claude', 'omp', 'agy', 'codex', 'herdr'].flatMap((name) =>
  ['.exe', '.cmd', '.bat', ''].map((end) => name + end),
);
const pathName = Object.keys(env).find((name) => name.toUpperCase() === 'PATH');
env[pathName] = env[pathName]
  .split(path.delimiter)
  .filter((folder) => !AGENTS.some((name) => fs.existsSync(path.join(folder, name))))
  .join(path.delimiter);

const engine = spawn(
  exe,
  ['serve_the_canvas_until_stdin_closes', '--exact', '--ignored', '--nocapture'],
  {
    env: {
      ...env,
      PA_E2E_HOME: home,
      PA_E2E_DIST: path.join(repository, 'dist'),
      PA_E2E_WORKSPACE: path.join(root, 'shop'),
    },
    cwd: root,
    stdio: ['pipe', 'pipe', 'pipe'],
    windowsHide: true,
  },
);
const ended = new Promise((resolve) => engine.on('exit', resolve));
const log = fs.createWriteStream(path.join(root, 'engine.log'));
engine.stderr.pipe(log);
const served = new Promise((resolve, reject) => {
  let said = '';
  engine.stdout.on('data', (data) => {
    said += data;
    const found = said.match(/URL (http:\S+)/);
    if (found) resolve(found[1]);
  });
  ended.then((status) => reject(new Error('the server ended with ' + status)));
});
/** Private bytes of the engine and of every process under it. */
const memory = (label) => {
  const command = `$a=Get-CimInstance Win32_Process|select ProcessId,ParentProcessId;$k=@(${engine.pid});do{$n=$k.Count;$k+=@($a|?{$k -contains $_.ParentProcessId -and $k -notcontains $_.ProcessId}|%{$_.ProcessId})}while($k.Count -gt $n);$k|select -Unique|%{$p=Get-Process -Id $_ -EA 0;if($p){"$($p.Name) $([math]::Round($p.PrivateMemorySize64/1MB,1))"}}`;
  const lines = execFileSync('powershell', ['-NoProfile', '-Command', command], {
    encoding: 'utf8',
    windowsHide: true,
  });
  console.log('MEMORY MB', label, lines.trim().split(/\r?\n/).join(', '));
};

let page;
let code = 0;
const until = async (label, expression, seconds = 40) => {
  for (let i = 0; i < seconds * 4; i += 1) {
    if (await page.js(expression)) return console.log('ok', label);
    await sleep(250);
  }
  await page.shot(path.join(out, 'fail.png'));
  throw new Error(label + ': ' + (await page.js('document.body.innerText.slice(0,600)')));
};
const press = (selector) =>
  page.js(`(document.querySelector(${JSON.stringify(selector)}).click(), true)`);
const escape = () => page.key({ key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
try {
  const url = await served;
  page = await openEdge(url);
  await until('both projects', 'document.querySelectorAll(".cv-group").length === 2');
  await until('the whole rail', 'document.querySelectorAll(".cv-rail button").length >= 15');
  await page.shot(path.join(out, 'canvas.png'));
  memory('with the canvas open');

  await page.js(
    '([...document.querySelectorAll(".cv-top button")].find((b) => /Phiên mới/.test(b.innerText + b.ariaLabel)).click(), true)',
  );
  await until('a session on the canvas', 'document.querySelector(".cv-face") !== null');
  await press('.cv-face');
  await until('its panel', 'document.querySelector(".company-drawer h2") !== null');
  const tabs = await page.js(
    '[...document.querySelectorAll(".company-drawer [role=tab]")].map((tab) => tab.id || tab.innerText)',
  );
  console.log('tabs', JSON.stringify(tabs));
  for (const index of tabs.keys()) {
    await page.js(
      `(document.querySelectorAll(".company-drawer [role=tab]")[${index}].click(), true)`,
    );
    await sleep(600);
    await page.shot(path.join(out, `panel-${index + 1}.png`));
  }

  const rail = await page.js(
    '[...document.querySelectorAll(".cv-rail button")].map((b) => b.getAttribute("aria-label"))',
  );
  for (const [index, label] of rail.entries()) {
    await press(`.cv-rail button[aria-label="${label}"]`);
    await sleep(1200);
    await page.shot(path.join(out, `rail-${String(index + 1).padStart(2, '0')}.png`));
    const text = await page.js(
      '(document.querySelector("[role=dialog]") ?? document.querySelector(".cv-main")).innerText.slice(0, 90)',
    );
    console.log('open', label, JSON.stringify(text));
    await page.js('document.activeElement?.blur()');
    await escape();
    await sleep(200);
  }
  await until('the page is still there', 'document.querySelector(".cv-rail") !== null');
  memory('after every page');
  if (page.errors.length > 0) throw new Error('page errors: ' + page.errors.length);
} catch (error) {
  code = 1;
  console.log('FAIL', error.message);
}
console.log('page errors', page?.errors.length, [...new Set(page?.errors)].join('\n'));
await page?.close();
engine.stdin.end();
const status = await Promise.race([ended, sleep(30_000).then(() => 'still running')]);
if (status !== 0) {
  console.log('FAIL the server did not end cleanly:', status);
  engine.kill();
  code = 1;
}
process.exit(code);
