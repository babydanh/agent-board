// `cloud-giao --don`: what came home is removed from the machine, and nothing else.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';

const SCRIPT = fileURLToPath(new URL('./cloud-giao', import.meta.url));
const SLUG = 'orch-o1-p1-1';
const BRANCH = `cloud/danh3-${SLUG}`;
const posix = process.platform !== 'win32';
const made = [];

/** A machine of its own in a temporary folder: home, repositories and tmux server. */
function machine({ status = 'xong', slug = SLUG, commit = true } = {}) {
  const dir = mkdtempSync(join(tmpdir(), 'pa-don-'));
  made.push(dir);
  const env = { ...process.env, HOME: dir, CLOUD_ROOT: dir, TMUX_TMPDIR: dir };
  // Inside tmux this would point at the real server.
  delete env.TMUX;
  delete env.TMUX_PANE;
  const sh = (cwd, ...args) => execFileSync(args[0], args.slice(1), { cwd, env }).toString().trim();
  const git = (cwd, ...args) =>
    sh(cwd, 'git', '-c', 'user.name=t', '-c', 'user.email=t@t', ...args);
  const origin = join(dir, 'origin.git');
  const repo = join(dir, 'sporto');
  const tree = join(dir, 'wt', `sporto-${slug}`);
  git(dir, 'init', '-q', '--bare', '-b', 'main', origin);
  git(dir, 'clone', '-q', origin, repo);
  writeFileSync(join(repo, '.gitignore'), 'node_modules/\n.env\n');
  git(repo, 'add', '.gitignore');
  git(repo, 'commit', '-qm', 'base');
  git(repo, 'push', '-q', 'origin', 'HEAD:main');
  const branch = `cloud/danh3-${slug}`;
  git(repo, 'worktree', 'add', '-q', '-b', branch, tree, 'origin/main');
  // A review or a look into something makes no commit, and pushes nothing back.
  if (commit) {
    writeFileSync(join(tree, 'work.txt'), 'done\n');
    git(tree, 'add', 'work.txt');
    git(tree, 'commit', '-qm', 'work');
    git(tree, 'push', '-q', 'origin', `HEAD:${branch}`);
  }
  mkdirSync(join(dir, '.cloud-viec'));
  const book = join(dir, '.cloud-viec', `${slug}.json`);
  writeFileSync(book, JSON.stringify({ slug, cwd: tree, branch, kind: 'sporto', status }));
  sh(dir, 'tmux', 'new-session', '-d', '-s', slug, 'sleep 600');
  const sessions = () =>
    spawnSync('tmux', ['list-sessions', '-F', '#{session_name}'], { env }).stdout.toString();
  const don = (...args) => {
    const run = spawnSync('bash', [SCRIPT, '--don', ...args], { env });
    return { code: run.status, said: `${run.stdout}${run.stderr}` };
  };
  const sha = git(tree, 'rev-parse', 'HEAD');
  const hasBranch = () => git(repo, 'branch', '--list', branch) !== '';
  const whole = () =>
    existsSync(tree) && existsSync(book) && hasBranch() && sessions().includes(slug);
  return { dir, env, repo, tree, book, branch, sha, git, don, sessions, hasBranch, whole };
}

after(() => {
  for (const dir of made) {
    const env = { ...process.env, TMUX_TMPDIR: dir };
    delete env.TMUX;
    spawnSync('tmux', ['kill-server'], { env });
    rmSync(dir, { recursive: true, force: true });
  }
});

test('what is done and pushed is removed, and a second time is harmless', { skip: !posix }, () => {
  const m = machine();
  mkdirSync(join(m.tree, 'node_modules'));
  writeFileSync(join(m.tree, 'node_modules', 'x'), 'cache');
  mkdirSync(join(m.tree, '.tsc-cache'));
  writeFileSync(join(m.tree, '.tsc-cache', 'x'), 'cache');
  // The code index hides itself with a .gitignore of its own.
  mkdirSync(join(m.tree, '.codegraph'));
  writeFileSync(join(m.tree, '.codegraph', '.gitignore'), '*\n');
  writeFileSync(join(m.tree, '.codegraph', 'codegraph.db'), 'index');
  const first = m.don(SLUG, m.sha);
  assert.equal(first.code, 0, first.said);
  assert.match(first.said, /^OK /m);
  assert.equal(existsSync(m.tree), false);
  assert.equal(existsSync(m.book), false);
  assert.equal(m.hasBranch(), false);
  assert.equal(m.sessions().includes(SLUG), false);
  const again = m.don(SLUG, m.sha);
  assert.equal(again.code, 0, again.said);
});

const kept = (name, spoil, reason) =>
  test(`${name}: everything stays and the reason is said`, { skip: !posix }, () => {
    const m = machine();
    const sha = spoil(m) ?? m.sha;
    const run = m.don(SLUG, sha);
    assert.notEqual(run.code, 0, run.said);
    assert.match(run.said, reason);
    assert.match(run.said, /^KB [0-9]+$/m);
    assert.equal(m.whole(), true, run.said);
  });

kept('an uncommitted file', (m) => writeFileSync(join(m.tree, 'new.txt'), 'x'), /^GIU .*new\.txt/m);
kept(
  'an ignored file that cannot be rebuilt',
  (m) => writeFileSync(join(m.tree, '.env'), 'x'),
  /^GIU .*\.env/m,
);
kept(
  'a commit added after the work came home',
  (m) => {
    writeFileSync(join(m.tree, 'later.txt'), 'x');
    m.git(m.tree, 'add', 'later.txt');
    m.git(m.tree, 'commit', '-qm', 'later');
  },
  /^GIU /m,
);
kept(
  'an untracked folder that is only named like a cache',
  (m) => {
    mkdirSync(join(m.tree, 'build'));
    writeFileSync(join(m.tree, 'build', 'deploy.sh'), 'x');
  },
  /^GIU .*build/m,
);
kept('the wrong commit', () => '0'.repeat(40), /^GIU /m);
kept(
  'work still going',
  (m) =>
    writeFileSync(
      m.book,
      JSON.stringify({ cwd: m.tree, branch: m.branch, kind: 'sporto', status: 'dang-lam' }),
    ),
  /^GIU .*chua bao xong/m,
);
kept(
  'a commit that origin never got',
  (m) => {
    m.git(m.repo, 'push', '-q', 'origin', `:${m.branch}`);
  },
  /^GIU /m,
);
kept(
  'a folder outside the work folder',
  (m) =>
    writeFileSync(
      m.book,
      JSON.stringify({ cwd: m.repo, branch: m.branch, kind: 'sporto', status: 'xong' }),
    ),
  /^GIU /m,
);

test("another's session is not touched", { skip: !posix }, () => {
  const m = machine({ slug: 'site-filter' });
  const run = m.don('site-filter', m.sha);
  assert.equal(run.code, 2, run.said);
  assert.equal(m.whole(), true);
});

/** `build/` is ignored on this machine only, so an untracked one of another test stays untracked. */
const ignoreBuild = (m) => writeFileSync(join(m.repo, '.git', 'info', 'exclude'), 'build/\n');

kept(
  'an ignored folder named build with no build file beside it',
  (m) => {
    ignoreBuild(m);
    mkdirSync(join(m.tree, 'build'));
    writeFileSync(join(m.tree, 'build', 'notes.md'), 'x');
  },
  /^GIU .*build/m,
);

test('a build folder beside its build file is thrown away', { skip: !posix }, () => {
  const m = machine();
  ignoreBuild(m);
  mkdirSync(join(m.tree, 'app', 'build'), { recursive: true });
  writeFileSync(join(m.tree, 'app', 'package.json'), '{}');
  writeFileSync(join(m.tree, 'app', 'build', 'out.js'), 'x');
  m.git(m.tree, 'add', 'app/package.json');
  m.git(m.tree, 'commit', '-qm', 'app');
  m.git(m.tree, 'push', '-q', 'origin', `HEAD:${m.branch}`);
  const run = m.don(SLUG, m.git(m.tree, 'rev-parse', 'HEAD'));
  assert.equal(run.code, 0, run.said);
  assert.equal(existsSync(m.tree), false);
});

test('work that made no commit is removed once origin has where it stood', { skip: !posix }, () => {
  const m = machine({ commit: false });
  const run = m.don(SLUG, m.sha);
  assert.equal(run.code, 0, run.said);
  assert.equal(existsSync(m.tree), false);
  assert.equal(m.hasBranch(), false);
});

test('without a commit it only says the size', { skip: !posix }, () => {
  const m = machine();
  const run = m.don(SLUG);
  assert.equal(run.code, 0, run.said);
  assert.match(run.said, /^KB [1-9][0-9]*$/m);
  assert.equal(m.whole(), true);
});

test('a run cut short after the folder is finished the next time', { skip: !posix }, () => {
  const m = machine();
  m.git(m.repo, 'worktree', 'remove', m.tree);
  const run = m.don(SLUG, m.sha);
  assert.equal(run.code, 0, run.said);
  assert.equal(m.hasBranch(), false);
  assert.equal(existsSync(m.book), false);
});
