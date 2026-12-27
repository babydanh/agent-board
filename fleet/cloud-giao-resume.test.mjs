// `cloud-giao --session` / `--resume`: a worker goes back to its session at the same path.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';

const SCRIPT = fileURLToPath(new URL('./cloud-giao', import.meta.url));
const SLUG = 'orch-o1-p1-1';
const SESSION = '0f0f0f0f-1111-2222-3333-444444444444';
const posix = process.platform !== 'win32';
const made = [];

/** A machine of its own, whose `claude` only writes down how it was started. */
function machine() {
  const dir = mkdtempSync(join(tmpdir(), 'pa-resume-'));
  made.push(dir);
  const bin = join(dir, 'bin');
  mkdirSync(bin);
  writeFileSync(join(bin, 'claude'), '#!/bin/sh\nprintf "%s\\n" "$@" >> "$HOME/argv.log"\n');
  chmodSync(join(bin, 'claude'), 0o755);
  // The session starts from a login shell, which rebuilds PATH.
  writeFileSync(join(dir, '.profile'), `PATH="${bin}:$PATH"\n`);
  const env = {
    ...process.env,
    HOME: dir,
    CLOUD_ROOT: dir,
    TMUX_TMPDIR: dir,
    PATH: `${bin}:${process.env.PATH}`,
    SHELL: '/bin/sh',
  };
  delete env.TMUX;
  delete env.TMUX_PANE;
  const git = (cwd, ...args) =>
    execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@t', ...args], { cwd, env })
      .toString()
      .trim();
  const origin = join(dir, 'origin.git');
  const repo = join(dir, 'sporto');
  git(dir, 'init', '-q', '--bare', '-b', 'main', origin);
  git(dir, 'clone', '-q', origin, repo);
  writeFileSync(join(repo, 'a.txt'), 'a\n');
  git(repo, 'add', 'a.txt');
  git(repo, 'commit', '-qm', 'base');
  git(repo, 'push', '-q', 'origin', 'HEAD:main');
  const tree = join(dir, 'wt', `sporto-${SLUG}`);
  const give = (...flags) => {
    const run = spawnSync('bash', [SCRIPT, ...flags, 'sporto', SLUG, 'danh3'], {
      env,
      input: 'lam viec',
    });
    return { code: run.status, said: `${run.stdout}${run.stderr}` };
  };
  const started = async () => {
    const log = join(dir, 'argv.log');
    for (let tries = 0; tries < 100 && !existsSync(log); tries++) {
      await new Promise((done) => setTimeout(done, 100));
    }
    const said = existsSync(log) ? readFileSync(log, 'utf8') : '';
    rmSync(log, { force: true });
    return said;
  };
  const end = () => spawnSync('tmux', ['kill-session', '-t', `=${SLUG}`], { env });
  // Where Claude Code keeps the transcript of a session started in `tree`.
  const transcript = join(
    dir,
    '.claude/projects',
    tree.replace(/[^A-Za-z0-9]/g, '-'),
    `${SESSION}.jsonl`,
  );
  const keep = () => {
    mkdirSync(join(transcript, '..'), { recursive: true });
    writeFileSync(transcript, '{}\n');
  };
  return { dir, env, repo, tree, git, give, started, end, keep, transcript };
}

after(() => {
  for (const dir of made) {
    const env = { ...process.env, TMUX_TMPDIR: dir };
    delete env.TMUX;
    spawnSync('tmux', ['kill-server'], { env });
    rmSync(dir, { recursive: true, force: true });
  }
});

test('a new session takes the number the app chose', { skip: !posix }, async () => {
  const m = machine();
  const run = m.give('--session', SESSION);
  assert.equal(run.code, 0, run.said);
  const argv = await m.started();
  assert.match(argv, new RegExp(`--session-id\\n${SESSION}\\n`));
  // The app brings the branch home: nobody asked for a pull request.
  assert.match(argv, /da push, KHONG tao PR/);
  const book = JSON.parse(readFileSync(join(m.dir, '.cloud-viec', `${SLUG}.json`), 'utf8'));
  assert.equal(book.session, SESSION);
});

test('the same session is opened again at the same path', { skip: !posix }, async () => {
  const m = machine();
  m.keep();
  const run = m.give('--resume', SESSION);
  assert.equal(run.code, 0, run.said);
  assert.match(run.said, new RegExp(`^OK ${SLUG} ${m.tree} `, 'm'));
  const argv = await m.started();
  assert.match(argv, new RegExp(`--resume\\n${SESSION}\\n`));
  assert.doesNotMatch(argv, /--session-id/);
  assert.ok(existsSync(m.transcript));
});

test('a folder that was not removed yet is used again', { skip: !posix }, async () => {
  const m = machine();
  assert.equal(m.give('--session', SESSION).code, 0);
  await m.started();
  m.end();
  writeFileSync(join(m.tree, 'half.txt'), 'half done\n');
  m.keep();
  const again = m.give('--resume', SESSION);
  assert.equal(again.code, 0, again.said);
  assert.equal(readFileSync(join(m.tree, 'half.txt'), 'utf8'), 'half done\n');
});

test('a session that is gone is said, and nothing is made', { skip: !posix }, () => {
  const m = machine();
  const run = m.give('--resume', SESSION);
  assert.equal(run.code, 9, run.said);
  assert.match(run.said, /Khong con phien cu/);
  assert.equal(existsSync(m.tree), false);
});

test('a session number that is not one is refused', { skip: !posix }, () => {
  const m = machine();
  for (const bad of ['--resume', '../x', 'abc']) {
    assert.equal(m.give('--resume', bad).code, 2, bad);
  }
});

test('a reopened session is read from where it stood', { skip: !posix }, () => {
  const m = machine();
  m.keep();
  const run = m.give('--resume', SESSION);
  assert.equal(run.code, 0, run.said);
  writeFileSync(m.transcript, '{}\n{"new":1}\n');
  // A board that never heard the answer asks from the start.
  const said = execFileSync('bash', [SCRIPT, '--tail', SLUG, '0'], { env: m.env }).toString();
  assert.match(said, /^FROM 3 /);
  assert.ok(said.endsWith('{"new":1}\n') && !said.includes('{}\n'), said);
});

test('a new session takes the folder a lost one left', { skip: !posix }, async () => {
  const m = machine();
  assert.equal(m.give('--session', SESSION).code, 0);
  await m.started();
  m.end();
  writeFileSync(join(m.tree, 'half.txt'), 'half done\n');
  const other = SESSION.replace(/0f/g, 'ab');
  const again = m.give('--session', other);
  assert.equal(again.code, 0, again.said);
  assert.match(await m.started(), new RegExp(`--session-id\\n${other}\\n`));
  assert.equal(readFileSync(join(m.tree, 'half.txt'), 'utf8'), 'half done\n');
});

test('a new session takes the branch a lost one left', { skip: !posix }, async () => {
  const m = machine();
  assert.equal(m.give('--session', SESSION).code, 0);
  await m.started();
  m.end();
  m.git(m.repo, 'worktree', 'remove', m.tree);
  const again = m.give('--session', SESSION.replace(/0f/g, 'ab'));
  assert.equal(again.code, 0, again.said);
});
