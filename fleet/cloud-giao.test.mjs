import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { dirname, join } from 'node:path';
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
