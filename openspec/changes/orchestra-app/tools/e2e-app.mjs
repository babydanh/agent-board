import fs from 'node:fs';
import path from 'node:path';
import { spawn, execFileSync } from 'node:child_process';
import net from 'node:net';
const [exe, mock, out] = process.argv.slice(2);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
fs.mkdirSync(out, { recursive: true });
const root = fs.mkdtempSync(path.join(out, 'run-'));
const home = path.join(root, 'home');
fs.mkdirSync(home);
const freePort = () =>
  new Promise((r) => {
    const s = net.createServer().listen(0, '127.0.0.1', () => {
      const p = s.address().port;
      s.close(() => r(p));
    });
  });
const git = (d, ...a) => execFileSync('git', ['-C', d, ...a], { encoding: 'utf8', stdio: 'pipe' });
const proj = (n) => {
  const d = path.join(root, n);
  fs.mkdirSync(d);
  execFileSync('git', ['init', '-q', '-b', 'main', d]);
  fs.writeFileSync(path.join(d, 'a.txt'), 'hello\n');
  git(d, 'add', '.');
  git(d, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', 'commit', '-qm', 'a');
  return d;
};
const p1 = proj('sporto');
const bare = path.join(root, 'remote.git');
execFileSync('git', ['init', '-q', '--bare', bare]);
git(p1, 'remote', 'add', 'origin', bare);
const mp = await freePort(),
  dp = await freePort();
const api = spawn('python', [mock, String(mp), path.join(root, 'seen.jsonl')], { stdio: 'ignore' });
await sleep(1500);
const env = {
  ...process.env,
  USERPROFILE: home,
  HOME: home,
  CLAUDE_CONFIG_DIR: path.join(home, '.claude'),
  ANTHROPIC_BASE_URL: 'http://127.0.0.1:' + mp,
  ANTHROPIC_API_KEY: 'dummy-for-mock',
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=' + dp,
  WEBVIEW2_USER_DATA_FOLDER: path.join(root, 'wv'),
};
for (const k of Object.keys(env))
  if (/^(ANTHROPIC_AUTH_TOKEN|CLAUDE_CODE_OAUTH_TOKEN)$/.test(k)) delete env[k];
const start = () => spawn(exe, [], { env, stdio: 'ignore' });
const cli = spawn('V:/cargo-target/pa-ram/debug/pixel-agents.exe', ['orchestra'], {
  env,
  cwd: process.env.REPO,
  stdio: ['ignore', 'pipe', 'inherit'],
});
let app = cli;
const url = await new Promise((r, j) => {
  let b = '';
  cli.stdout.on('data', (d) => {
    b += d;
    const m = b.match(/http:\S+/);
    if (m) r(m[0]);
  });
  cli.on('exit', (c) => j(Error('cli exit ' + c)));
});
const edge = spawn(
  'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
  [
    '--headless=new',
    '--disable-gpu',
    '--no-first-run',
    '--window-size=1440,900',
    '--user-data-dir=' + path.join(root, 'edge'),
    '--remote-debugging-port=' + dp,
    url,
  ],
  { stdio: 'ignore' },
);
const winshot = (n) =>
  execFileSync(
    'powershell',
    [
      '-NoProfile',
      '-ExecutionPolicy',
      'Bypass',
      '-File',
      path.join(path.dirname(out), 'winshot.ps1'),
      String(app.pid),
      path.join(out, n + '.png'),
    ],
    { encoding: 'utf8' },
  );
const tree = () =>
  JSON.parse(
    execFileSync(
      'powershell',
      [
        '-NoProfile',
        '-Command',
        '$a=Get-CimInstance Win32_Process|select ProcessId,ParentProcessId,Name;$k=@(' +
          app.pid +
          ');do{$n=$k.Count;$k+=@($a|?{$k -contains $_.ParentProcessId -and $k -notcontains $_.ProcessId}|%{$_.ProcessId})}while($k.Count -gt $n);ConvertTo-Json @($k|%{$p=Get-Process -Id $_ -EA 0;if($p){@{id=$_;n=$p.Name;mb=[math]::Round($p.PrivateMemorySize64/1MB)}}})',
      ],
      { encoding: 'utf8' },
    ),
  );
const mem = (l) => {
  const t = tree();
  const by = {};
  for (const p of t) by[p.n] = (by[p.n] || 0) + p.mb;
  console.log('MEM', l, JSON.stringify(by));
};
let ws,
  id = 0;
const wait = new Map();
async function attach() {
  for (let i = 0; i < 20; i++) {
    try {
      const l = await (await fetch('http://127.0.0.1:' + dp + '/json')).json();
      const t = l.find((x) => x.type === 'page' && x.url.startsWith('http://127.0.0.1'));
      if (t) {
        ws = new WebSocket(t.webSocketDebuggerUrl);
        await new Promise((r, j) => {
          ws.onopen = r;
          ws.onerror = j;
        });
        ws.onmessage = (e) => {
          const m = JSON.parse(e.data);
          if (m.id) {
            wait.get(m.id)?.(m);
            wait.delete(m.id);
          } else if (
            m.method === 'Runtime.exceptionThrown' ||
            (m.method === 'Log.entryAdded' && m.params.entry.level === 'error')
          )
            console.log(
              'PAGE',
              JSON.stringify(m.params)
                .replace(/token=[\w-]+/g, 'token=…')
                .slice(0, 300),
            );
        };
        await cdp('Runtime.enable');
        await cdp('Log.enable');
        return;
      }
    } catch {}
    await sleep(500);
  }
  try {
    console.log('JSON', await (await fetch('http://127.0.0.1:' + dp + '/json')).text());
  } catch (e) {
    console.log('no debug port', e.cause?.code);
  }
  console.log('exit', app.exitCode, JSON.stringify(tree()));
  try {
    console.log('health', (await fetch('http://127.0.0.1:3198/api/health')).status);
  } catch (e) {
    console.log('no server', e.cause?.code);
  }
  console.log(
    execFileSync(
      'powershell',
      [
        '-NoProfile',
        '-Command',
        'Get-Process -Id ' +
          app.pid +
          "|select MainWindowTitle,Responding|fl;Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe' and ParentProcessId=" +
          app.pid +
          '"|%{$_.CommandLine}',
      ],
      { encoding: 'utf8' },
    ).slice(0, 2500),
  );
  throw Error('no page');
}
const cdp = (method, params = {}) =>
  new Promise((r) => {
    wait.set(++id, r);
    ws.send(JSON.stringify({ id, method, params }));
  });
const js = async (e) => {
  const r = await cdp('Runtime.evaluate', {
    expression: e,
    awaitPromise: true,
    returnByValue: true,
  });
  if (r.result.exceptionDetails)
    throw Error(JSON.stringify(r.result.exceptionDetails).slice(0, 300));
  return r.result.result.value;
};
const shot = async (n) => {
  const r = await cdp('Page.captureScreenshot', { format: 'png' });
  fs.writeFileSync(path.join(out, n + '.png'), Buffer.from(r.result.data, 'base64'));
};
const until = async (l, e, s = 60) => {
  for (let i = 0; i < s * 4; i++) {
    if (await js(e)) return console.log('ok', l);
    await sleep(250);
  }
  await shot('fail');
  console.log('FAIL', l, await js('document.body.innerText.slice(0,900)'));
  throw Error(l);
};
const type = async (sel, t) => {
  await js('document.querySelector(' + JSON.stringify(sel) + ').focus()');
  await cdp('Input.insertText', { text: t });
};
const enter = () =>
  cdp('Input.dispatchKeyEvent', {
    type: 'keyDown',
    key: 'Enter',
    code: 'Enter',
    windowsVirtualKeyCode: 13,
    text: '\r',
  });
const click = (t) =>
  js(
    '(()=>{const b=[...document.querySelectorAll("button")].find(b=>b.textContent.trim()===' +
      JSON.stringify(t) +
      '&&b.checkVisibility());b?.click();return !!b})()',
  );
const S = (o) => 'SCRIPT:' + Buffer.from(JSON.stringify(o)).toString('base64');
let code = 0;
try {
  await attach();
  await until('first run', '!!document.querySelector("form.mk.first")');
  await shot('1-first');
  mem('window, none');
  const make = async (n, d) => {
    await type('input[name=name]', n);
    await type('input[name=folder]', d);
    await enter();
  };
  await make('Cáo', path.join(root, 'khong-co'));
  await until('bad folder refused', '!!document.querySelector("form.mk .err")');
  await js('document.querySelector("input[name=folder]").select()');
  await type('input[name=folder]', p1);
  await enter();
  await until('created', '!!document.querySelector(".lead")');
  const sub1 = S([[['Read', { file_path: 'a.txt' }]], ['Đã sửa, 12 test qua']]),
    sub2 = S([
      [['Bash', { command: 'git push origin main', description: 'đẩy' }]],
      ['Đã đưa lên nhánh'],
    ]);
  const planText =
    'Mình chia 3 phần.\n' +
    '\x60\x60\x60plan\n' +
    JSON.stringify([
      { id: '1', title: 'Sửa lưu đội hình', after: [] },
      { id: '2', title: 'Đưa lên nhánh', after: [] },
      { id: '3', title: 'Soát lại', after: ['1', '2'] },
    ]) +
    '\n\x60\x60\x60';
  await type(
    '.dock input',
    'Sửa lưu đội hình ' +
      S([
        [
          planText,
          [
            'Agent',
            { description: 'Sửa lưu đội hình', prompt: sub1, subagent_type: 'general-purpose' },
          ],
          [
            'Agent',
            { description: 'Đưa lên nhánh', prompt: sub2, subagent_type: 'general-purpose' },
          ],
        ],
        ['Đang chờ hai phần.'],
      ]),
  );
  await enter();
  const t0 = Date.now();
  await until(
    'push asks',
    '!!document.querySelector(".cmd")&&document.body.innerText.includes("git push origin main")',
    90,
  );
  console.log('first ask after s', (Date.now() - t0) / 1000);
  await sleep(1500);
  await shot('2-ask');
  mem('running');
  console.log('not pushed before answer:', git(bare, 'branch', '--list').trim() === '');
  if (!(await click('Cho phép'))) throw Error('no allow');
  await until('answered', '!document.querySelector(".cmd")');
  for (let i = 0; i < 60 && !git(bare, 'branch', '--list').trim(); i++) await sleep(250);
  console.log('pushed after allow:', git(bare, 'branch', '--list').trim());
  await until(
    'turn over',
    'document.querySelector(".lead").innerText.includes("Xong")||document.querySelector(".lead").innerText.includes("rảnh")',
    60,
  );
  await sleep(500);
  await shot('3-done');
  await js('document.querySelector(".lead button").click()');
  await sleep(700);
  await shot('4-chat');
  console.log(
    'chat hides plan block:',
    !(await js('document.querySelector(".sheet").innerText')).includes('"after"'),
  );
  // The features of orchestra-full, on the same conductor.
  if (!(await click('Terminal'))) throw Error('no terminal tab');
  await until('terminal runs', '!!document.querySelector(".terminalBar .x:not(:disabled)")', 30);
  await sleep(4000);
  await js('document.querySelector(".xterm-helper-textarea").focus()');
  await cdp('Input.insertText', { text: 'echo a > made-in-terminal.txt' });
  await enter();
  for (let i = 0; i < 80 && !fs.existsSync(path.join(p1, 'made-in-terminal.txt')); i++)
    await sleep(250);
  console.log(
    'terminal wrote in the project:',
    fs.existsSync(path.join(p1, 'made-in-terminal.txt')),
  );
  await shot('f-terminal');
  await js('document.querySelector("[aria-label=\\"Đóng terminal\\"]").click()');
  await until('terminal ended', '!!document.querySelector(".terminalBar .b")', 15);
  await click('Chia sẻ');
  await until(
    'share off',
    '[...document.querySelectorAll("button")].some(b=>b.textContent.trim()==="Tạo link")',
    15,
  );
  await click('Tạo link');
  await until('share on', '!!document.querySelector("[aria-label=\\"Link chỉ xem\\"]")', 15);
  const link = await js('document.querySelector("[aria-label=\\"Link chỉ xem\\"]").value');
  console.log('link is not the app:', new URL(link).port !== new URL(url).port);
  console.log('link opens:', (await fetch(link)).status);
  await click('Tắt link');
  await until(
    'share ended',
    '[...document.querySelectorAll("button")].some(b=>b.textContent.trim()==="Tạo link")',
    15,
  );
  const dead = await fetch(link).then(
    (r) => r.status,
    () => 'closed',
  );
  console.log('link after its end:', dead);
  await click('Trò chuyện');
  fs.mkdirSync(path.join(p1, '.claude', 'commands'), { recursive: true });
  fs.writeFileSync(path.join(p1, '.claude', 'commands', 'thu.md'), 'Lệnh thử\n');
  await type('.sheet input:not([type=file])', '/');
  await until('slash offers', 'document.querySelector(".sheet").innerText.includes("/thu")', 15);
  await shot('f-slash');
  await js('document.querySelector(".sheet input:not([type=file])").select()');
  await cdp('Input.dispatchKeyEvent', {
    type: 'keyDown',
    key: 'Backspace',
    code: 'Backspace',
    windowsVirtualKeyCode: 8,
  });
  await js(
    'window.dispatchEvent(new KeyboardEvent("keydown",{key:"k",ctrlKey:true,bubbles:true}))',
  );
  await until('search opens', '!!document.querySelector("input[type=search]")', 10);
  await type('input[type=search]', 'đội hình');
  await until(
    'search finds',
    '[...document.querySelectorAll("li b")].some(b=>/Cáo|đội hình/.test(b.textContent))',
    30,
  );
  await shot('f-search');
  await js(
    'document.querySelector("input[type=search]").closest("header").querySelector("button").click()',
  );
  mem('after the features');
  for (const n of ['Cú', 'Rái', 'Mực']) {
    const d = proj('p-' + n.normalize('NFD').replace(/[^\w]/g, '').replace(/đ/g, 'd'));
    await js(
      '[...document.querySelectorAll("button")].find(b=>/Thêm/.test(b.getAttribute("aria-label")||"")).click()',
    );
    await until('form ' + n, '!!document.querySelector("form.mk")', 10);
    await make(n, d);
    await until('made ' + n, '!document.querySelector("form.mk")', 10);
  }
  console.log('waiting for the idle exit');
  for (let i = 0; i < 90 && tree().some((p) => /claude/i.test(p.n)); i++) await sleep(1000);
  console.log('claude processes when idle:', tree().filter((p) => /claude/i.test(p.n)).length);
  mem('4 idle, window open');
  await shot('5-four');
  // phase 2: the desktop app on the same home
  execFileSync('taskkill', ['/F', '/T', '/PID', String(cli.pid)], { stdio: 'pipe' });
  try {
    execFileSync('taskkill', ['/F', '/T', '/PID', String(edge.pid)], { stdio: 'pipe' });
  } catch {}
  await sleep(1500);
  app = start();
  await sleep(9000);
  mem('app: 4 idle, window open');
  console.log(winshot('6-app'));
  execFileSync('taskkill', ['/PID', String(app.pid)], { stdio: 'pipe' });
  await sleep(6000);
  console.log('app alive after window close:', app.exitCode === null);
  mem('app: 4 idle, window closed');
  const second = start();
  await sleep(6000);
  console.log('second launch exited:', second.exitCode !== null);
  console.log(winshot('7-back'));
} catch (e) {
  code = 1;
  console.log('ERROR', e.message);
} finally {
  let kids = [];
  try {
    kids = tree().map((p) => p.id);
  } catch {}
  try {
    execFileSync('taskkill', ['/F', '/PID', String(app.pid)], { stdio: 'pipe' });
  } catch {}
  try {
    execFileSync('taskkill', ['/F', '/T', '/PID', String(edge.pid)], { stdio: 'pipe' });
  } catch {}
  await sleep(3000);
  const left = kids.filter((k) => {
    try {
      process.kill(k, 0);
      return true;
    } catch {
      return false;
    }
  });
  console.log('left after kill:', left.length);
  api.kill();
  process.exit(code);
}
