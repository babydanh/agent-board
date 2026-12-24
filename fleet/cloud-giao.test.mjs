import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { dirname, join } from 'node:path';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';

const script = join(dirname(fileURLToPath(import.meta.url)), 'cloud-giao');
// On Windows `bash` on PATH is often WSL's launcher (System32\bash.exe), not a shell for this file.
const BASH = process.platform === 'win32' ? (process.env.GIT_BASH ?? 'C:/Program Files/Git/bin/bash.exe') : 'bash';
const run = (...args) => spawnSync(BASH, [script, ...args], { encoding: 'utf8', input: '' });

test('the script is valid bash', () => {
  assert.equal(spawnSync(BASH, ['-n', script], { encoding: 'utf8' }).status, 0);
});

test('an unknown engine is refused before anything is touched', () => {
  const result = run('--engine', 'codex', 'web', 'viec-mot', 'danh');
  assert.equal(result.status, 2);
  assert.match(result.stdout, /Engine/);
});

test('the old argument order (no flag) still reaches the repo check, and an unsafe repo name is still refused', () => {
  assert.equal(run('../etc', 'viec-mot', 'danh').status, 2);
  assert.equal(run('--engine', 'omp', 'a/b', 'viec-mot', 'danh').status, 2);
});

test('every shell-unsafe or path-like repo name is refused with code 2 and the "Repo phai la" message', () => {
  for (const name of ['', '.', '..', '-rf', '.hidden', 'a b', 'x;reboot', 'x$(id)', 'a\\b', 'a'.repeat(101)]) {
    const result = run(name, 'viec-mot', 'danh');
    assert.equal(result.status, 2, `name ${JSON.stringify(name)}`);
    assert.match(result.stdout, /^Repo phai la/, `name ${JSON.stringify(name)}`);
  }
});

test('a plain repository folder name passes the name check (it stops later, on the machine, not with code 2)', () => {
  for (const name of ['HethongQuanLiITService', 'my.repo_1', 'web', 'backend']) {
    assert.notEqual(run(name, 'viec-mot', 'danh').status, 2, name);
  }
});

test('--tail gives what the session wrote since the offset, and nothing for a name it does not know', () => {
  const home = mkdtempSync(join(tmpdir(), 'cloud-giao-'));
  try {
    const project = join(home, '.claude/projects/-data-home-wt-web-viec-mot');
    mkdirSync(join(home, '.cloud-viec'), { recursive: true });
    mkdirSync(project, { recursive: true });
    const job = { cwd: '/data/home/wt/web-viec.mot', session: 'abc-1', engine: 'claude' };
    writeFileSync(join(home, '.cloud-viec/viec-mot.json'), JSON.stringify(job));
    writeFileSync(join(project, 'abc-1.jsonl'), 'một\nhai\n');
    const tail = (slug, offset) =>
      spawnSync(BASH, [script, '--tail', slug, offset], {
        encoding: 'utf8',
        env: { ...process.env, HOME: home },
      });
    assert.equal(tail('viec-mot', '0').stdout, 'FROM 0 dang-lam\nmột\nhai\n');
    // "một\n" is six bytes.
    assert.equal(tail('viec-mot', '6').stdout, 'FROM 6 dang-lam\nhai\n');
    // Past the end, as after a new transcript: from the start again.
    assert.equal(tail('viec-mot', '999').stdout, 'FROM 0 dang-lam\nmột\nhai\n');
    assert.equal(tail('khac', '0').status, 4);
    writeFileSync(join(home, '.cloud-viec/xong.json'), JSON.stringify({ ...job, engine: 'omp', session: null, status: 'xong' }));
    assert.equal(tail('xong', '0').stdout, 'FROM 0 xong\n');
    writeFileSync(join(project, 'abc-1.jsonl'), `${'a'.repeat(200001)}\nhai\n`);
    assert.equal(tail('viec-mot', '0').stdout, 'FROM 200000 dang-lam\n');
    assert.equal(tail('../x', '0').status, 2);
    assert.equal(tail('viec-mot', '1;id').status, 2);
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});
