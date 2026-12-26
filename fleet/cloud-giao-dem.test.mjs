// `cloud-giao --tail` counts what the work changed, on the machine, with the answer already asked.
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const SCRIPT = fileURLToPath(new URL('./cloud-giao', import.meta.url));

test('--tail counts commits and uncommitted work since the branch left main', () => {
  const home = mkdtempSync(join(tmpdir(), 'pa-dem-'));
  try {
    const repo = join(home, 'repo');
    mkdirSync(repo);
    const git = (...args) =>
      execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@t', ...args], { cwd: repo });
    git('init', '-q', '-b', 'cloud/danh3-viec');
    writeFileSync(join(repo, 'a.txt'), '1\n2\n3\n');
    git('add', 'a.txt');
    git('commit', '-qm', 'base');
    // Where the branch left the remote's main.
    git('update-ref', 'refs/remotes/origin/main', 'HEAD');
    writeFileSync(join(repo, 'a.txt'), '1\nhai\n3\n');
    git('commit', '-qam', 'work');
    // Not committed: one new file of two lines, and a binary one.
    writeFileSync(join(repo, 'new.txt'), 'x\ny\n');
    writeFileSync(join(repo, 'blob.bin'), Buffer.from([0, 1, 2, 10, 0]));
    mkdirSync(join(home, '.cloud-viec'));
    writeFileSync(join(home, '.cloud-viec/viec.json'), JSON.stringify({ cwd: repo }));
    const tail = spawnSync('bash', [SCRIPT, '--tail', 'viec', '0'], {
      encoding: 'utf8',
      env: { ...process.env, HOME: home },
    });
    assert.equal(tail.stdout, 'FROM 0 dang-lam\nDEM 3 1 3\n');
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});
