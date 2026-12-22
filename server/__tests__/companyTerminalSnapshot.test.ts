import { randomUUID } from 'node:crypto';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { PtyClient } from '../src/company/ptyClient.js';
import type { PtySpawnSpec } from '../src/company/ptyHost.js';

/**
 * TC-TERM-SNAP-01 (task 2.2): a client attaching late to a PTY of the Rust
 * helper sees the same screen the Node helper would have given it. Every
 * scenario of the 2.1 corpus (contract/terminal/record.mjs) runs as a scripted
 * program in a real PTY of the Rust helper; its snapshot is then scored with
 * the 2.1 comparator (contract/terminal/compare.mjs) against the Node
 * serializer fed the same live stream and against that live stream itself,
 * taking per check the better of the two, with the 2.1 gate: every character
 * and every cursor equal, at least 99% of the attributes.
 */
const RUST_PTY_HOST = process.env.PIXEL_AGENTS_PTY_HOST ?? '';

const REPO_ROOT = path.resolve(__dirname, '..', '..');
const RECORD = path.join(REPO_ROOT, 'contract', 'terminal', 'record.mjs');
const COMPARE = path.join(REPO_ROOT, 'contract', 'terminal', 'compare.mjs');
const EXIT_ALT = Buffer.from('\x1b[?1049l');
const GATE = { chars: 1, attrs: 0.99 };

/**
 * The scripted program: writes one scenario, then a window-title marker
 * (no screen effect) and stays up so the session can be snapshotted. The
 * scenario name comes first so record.mjs does not take itself for the entry.
 */
const EMIT = [
  'const [name, file] = process.argv.slice(1);',
  "import(require('node:url').pathToFileURL(file).href).then(({ SCENARIOS }) => {",
  "  process.stdout.write(Buffer.from(SCENARIOS[name].build(), 'utf-8'));",
  "  process.stdout.write('\\x1b]0;tc-snap-done\\x07');",
  '  setInterval(() => {}, 60_000);',
  '});',
].join('\n');

interface Model {
  readonly type: string;
}
interface Score {
  cells: number;
  charsOk: number;
  attrsOk: number;
  cursorOk: boolean;
  firstDiff: unknown;
}
interface Comparator {
  liveModel(bytes: Buffer, cols: number, rows: number): Promise<Model>;
  replayModel(bytes: Buffer, cols: number, rows: number): Promise<Model>;
  nodeSnapshot(bytes: Buffer, cols: number, rows: number): Promise<string>;
  scoreModels(ref: Model, cand: Model): Score;
}
interface Scenario {
  readonly cols: number;
  readonly rows: number;
}

/** The 2.1 rule (compare.mjs bestOf): the better of "vs Node" and "vs live" counts. */
function bestOf(vsNode: Score, vsLive: Score): Score {
  const ratio = (s: Score) => (s.cells === 0 ? 2 : (s.charsOk + s.attrsOk) / s.cells);
  const best = ratio(vsLive) >= ratio(vsNode) ? vsLive : vsNode;
  return { ...best, cursorOk: vsNode.cursorOk || vsLive.cursorOk };
}

describe.skipIf(RUST_PTY_HOST === '')('TC-TERM-SNAP-01 late attach on the Rust helper', () => {
  let client: PtyClient;
  let compare: Comparator;
  let scenarios: Record<string, Scenario>;
  const live = new Map<string, Buffer[]>();

  beforeAll(async () => {
    compare = (await import(pathToFileURL(COMPARE).href)) as Comparator;
    ({ SCENARIOS: scenarios } = (await import(pathToFileURL(RECORD).href)) as {
      SCENARIOS: Record<string, Scenario>;
    });
    client = await PtyClient.start({ helperScript: RUST_PTY_HOST });
    client.onEvent((event) => {
      if (event.type === 'data') live.get(event.sessionId)?.push(Buffer.from(event.data, 'base64'));
    });
  });

  afterAll(async () => {
    await client?.dispose();
  });

  /** Runs one scenario and returns the live stream and the Rust snapshot. */
  async function capture(name: string, { cols, rows }: Scenario) {
    const sessionId = randomUUID();
    const chunks: Buffer[] = [];
    live.set(sessionId, chunks);
    const spec: PtySpawnSpec = {
      file: process.execPath,
      args: ['-e', EMIT, name, RECORD],
      cwd: REPO_ROOT,
      env: { ...process.env } as Record<string, string>,
      cols,
      rows,
      term: 'xterm-256color',
    };
    const done = new Promise<void>((resolve) => {
      const stop = client.onEvent((event) => {
        if (event.sessionId !== sessionId || event.type !== 'data') return;
        if (!Buffer.concat(chunks).includes('tc-snap-done')) return;
        stop();
        resolve();
      });
    });
    await client.spawnPty(sessionId, spec);
    await done;
    const snapshot = Buffer.from(await client.snapshot(sessionId), 'base64');
    await client.kill(sessionId);
    live.delete(sessionId);
    return { stream: Buffer.concat(chunks), snapshot };
  }

  async function score(stream: Buffer, snapshot: Buffer, cols: number, rows: number) {
    const nodeSnap = Buffer.from(await compare.nodeSnapshot(stream, cols, rows), 'utf-8');
    const alt = (await compare.liveModel(stream, cols, rows)).type === 'alternate';
    const phases = alt ? [Buffer.alloc(0), EXIT_ALT] : [Buffer.alloc(0)];
    const scores: Score[] = [];
    for (const phase of phases) {
      const cand = await compare.replayModel(Buffer.concat([snapshot, phase]), cols, rows);
      const vsNode = compare.scoreModels(
        await compare.replayModel(Buffer.concat([nodeSnap, phase]), cols, rows),
        cand,
      );
      const vsLive = compare.scoreModels(
        await compare.liveModel(Buffer.concat([stream, phase]), cols, rows),
        cand,
      );
      scores.push(bestOf(vsNode, vsLive));
    }
    return scores;
  }

  it('rebuilds every corpus scenario within the 2.1 gate', async () => {
    const total = { cells: 0, charsOk: 0, attrsOk: 0, checks: 0, cursorOk: 0 };
    const misses: string[] = [];
    for (const [name, scenario] of Object.entries(scenarios)) {
      const { stream, snapshot } = await capture(name, scenario);
      for (const s of await score(stream, snapshot, scenario.cols, scenario.rows)) {
        total.cells += s.cells;
        total.charsOk += s.charsOk;
        total.attrsOk += s.attrsOk;
        total.checks += 1;
        total.cursorOk += s.cursorOk ? 1 : 0;
        if (s.charsOk !== s.cells || !s.cursorOk) {
          misses.push(`${name}: ${JSON.stringify({ ...s, firstDiff: s.firstDiff })}`);
        }
      }
    }

    expect(misses).toEqual([]);
    expect(total.cursorOk).toBe(total.checks);
    expect(total.charsOk / total.cells).toBeGreaterThanOrEqual(GATE.chars);
    expect(total.attrsOk / total.cells).toBeGreaterThanOrEqual(GATE.attrs);
  }, 180_000);
});
