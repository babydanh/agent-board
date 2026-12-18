import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const SCRIPT = path.join(path.dirname(fileURLToPath(import.meta.url)), 'domain-edges.mjs');

/** Writes a tiny repo tree: one service module, the assembly file, a consumer, a test and an internal module. */
function fixture() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'domain-edges-'));
  const files = {
    'server/src/herdr/herdrLink.ts': [
      'export interface HerdrLink { snapshot(): unknown }',
      'export function createHerdrLink(): HerdrLink { return { snapshot: () => null }; }',
    ].join('\n'),
    // Internal module of the same service: its import of herdrLink is not a domain edge.
    'server/src/herdr/sleepingSessions.ts':
      "import type { HerdrLink } from './herdrLink.js';\nexport class SleepRegistry {}",
    'server/src/cli.ts': [
      "import * as path from 'path';",
      "import { createHerdrLink } from './herdr/herdrLink.js';",
      '',
      'const herdr = createHerdrLink();',
    ].join('\n'),
    'server/src/share/targets.ts': [
      'import type {',
      '  HerdrLink,',
      "} from '../herdr/herdrLink.js';",
      'export type T = HerdrLink;',
    ].join('\n'),
    'server/src/__tests__/herdrLink.test.ts':
      "import { createHerdrLink } from '../herdr/herdrLink.js';\ncreateHerdrLink();",
  };
  for (const [rel, text] of Object.entries(files)) {
    fs.mkdirSync(path.dirname(path.join(root, rel)), { recursive: true });
    fs.writeFileSync(path.join(root, rel), text);
  }
  return root;
}

function run(root, ...args) {
  return spawnSync(process.execPath, [SCRIPT, '--root', root, ...args], { encoding: 'utf8' });
}

const EXPECTED = [
  'herdr,createHerdrLink,server/src/cli.ts,server/src/cli.ts:2',
  'herdr,createHerdrLink,server/src/cli.ts#herdr,server/src/cli.ts:4',
  'herdr,HerdrLink,server/src/share/targets.ts,server/src/share/targets.ts:1',
];

test('prints import and construction edges as CSV, skipping tests and the service own modules', () => {
  const result = run(fixture());
  assert.equal(result.status, 0, result.stderr);
  const lines = result.stdout.trim().split('\n');
  assert.equal(lines[0], 'service,interface,consumer,file:line');
  assert.deepEqual(lines.slice(1).sort(), [...EXPECTED].sort());
});

test('--check exits 0 when every edge is in the allow-list', () => {
  const root = fixture();
  const allow = path.join(root, 'allow.json');
  fs.writeFileSync(
    allow,
    JSON.stringify({ edges: EXPECTED.map((row) => row.split(',').slice(0, 3).join(',')) }),
  );
  const result = run(root, '--check', '--allow', allow);
  assert.equal(result.status, 0, result.stdout + result.stderr);
});

test('--check exits 1 and names an edge missing from the allow-list', () => {
  const root = fixture();
  const allow = path.join(root, 'allow.json');
  const allowed = EXPECTED.filter((row) => !row.includes('targets.ts')).map((row) =>
    row.split(',').slice(0, 3).join(','),
  );
  fs.writeFileSync(allow, JSON.stringify({ edges: allowed }));
  const result = run(root, '--check', '--allow', allow);
  assert.equal(result.status, 1);
  assert.match(result.stderr, /herdr,HerdrLink,server\/src\/share\/targets\.ts/);
});

test('allow-list entries ignore line numbers, so moving code does not fail the check', () => {
  const root = fixture();
  const cli = path.join(root, 'server/src/cli.ts');
  fs.writeFileSync(cli, '// moved\n// moved\n' + fs.readFileSync(cli, 'utf8'));
  const allow = path.join(root, 'allow.json');
  fs.writeFileSync(
    allow,
    JSON.stringify({ edges: EXPECTED.map((row) => row.split(',').slice(0, 3).join(',')) }),
  );
  assert.equal(run(root, '--check', '--allow', allow).status, 0);
});
