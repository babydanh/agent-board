// Terminal snapshot comparator (task 2.1, design §7).
//
// For every corpus file (contract/terminal/corpus/<scenario>.<cols>x<rows>.bin):
//   live      = the byte stream written into @xterm/headless (what the browser shows)
//   reference = the Node serializer (@xterm/addon-serialize, as ptyHost.ts uses it)
//               replayed into a fresh @xterm/headless (what a late attach shows today)
//   candidate = rust/tools/snapshot-probe/src/main.rs output for one Rust
//               emulator, replayed into a fresh @xterm/headless
// and scores each candidate cell by cell against the reference and against live.
// The gate takes, per file, the better of the two (see bestOf). When the
// alternate screen is up, the hidden normal buffer is scored too, after writing
// ESC[?1049l into every terminal.
//
// Usage: node contract/terminal/compare.mjs [--verbose] [--json] [--probe <exe>]
//        [--candidates vt100,vt100-native,alacritty,wezterm]
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

import serializePkg from '@xterm/addon-serialize';
import headlessPkg from '@xterm/headless';

const { Terminal } = headlessPkg;
const { SerializeAddon } = serializePkg;

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(HERE, '..', '..');
const CORPUS = path.join(HERE, 'corpus');
const CANDIDATES = ['vt100', 'vt100-native', 'alacritty', 'wezterm'];
// Same scrollback as the Node mirror (server/src/company/ptyHost.ts).
const SCROLLBACK = 5000;
const EXIT_ALT = '\x1b[?1049l';
const GATE = { chars: 1, attrs: 0.99 };

export function parseCorpusName(name) {
  const match = /^(.+)\.(\d+)x(\d+)\.bin$/.exec(name);
  if (!match) throw new Error(`corpus file name must be <scenario>.<cols>x<rows>.bin: ${name}`);
  return { scenario: match[1], cols: Number(match[2]), rows: Number(match[3]) };
}

async function feed(data, cols, rows) {
  const term = new Terminal({ cols, rows, scrollback: SCROLLBACK, allowProposedApi: true });
  await write(term, data);
  return term;
}

function write(term, data) {
  return new Promise((resolve) => term.write(data, resolve));
}

function cellFlags(c) {
  const bits = [
    c.isBold(),
    c.isDim(),
    c.isItalic(),
    c.isUnderline(),
    c.isBlink(),
    c.isInverse(),
    c.isInvisible(),
    c.isStrikethrough(),
    c.isOverline(),
  ];
  return bits.reduce((acc, on, i) => (on ? acc | (1 << i) : acc), 0);
}

const PALETTE_16 = 16777216;
const PALETTE_256 = 33554432;

// xterm reports colour -1 in default mode, and keeps SGR 31 (16-colour mode) apart
// from SGR 38;5;1 (256-colour mode) although both paint palette slot 1. Fold both
// so cells that render the same compare equal.
function colorKey(mode, color) {
  if (mode === 0) return 'd';
  if (mode === PALETTE_16 || mode === PALETTE_256) return `p${color}`;
  return `rgb${color}`;
}

function cellOf(c) {
  // A never-written cell ('') and a written space render the same in xterm.js.
  const ch = c.getChars() || ' ';
  const attr = [
    colorKey(c.getFgColorMode(), c.getFgColor()),
    colorKey(c.getBgColorMode(), c.getBgColor()),
    cellFlags(c),
  ].join(',');
  return { ch, w: c.getWidth(), attr };
}

const BLANK = { ch: ' ', w: 1, attr: 'd,d,0' };
const isBlank = (cell) => cell.ch === BLANK.ch && cell.w === BLANK.w && cell.attr === BLANK.attr;

/** Plain-data view of the active buffer of a terminal. */
export function extract(term) {
  const buffer = term.buffer.active;
  const lines = [];
  for (let y = 0; y < buffer.length; y++) {
    const line = buffer.getLine(y);
    const cells = [];
    for (let x = 0; x < term.cols; x++) cells.push(cellOf(line.getCell(x)));
    lines.push({ wrapped: line.isWrapped, cells });
  }
  return {
    type: buffer.type,
    cols: term.cols,
    rows: term.rows,
    lines,
    cursorX: buffer.cursorX,
    cursorY: buffer.cursorY,
    modes: JSON.stringify(term.modes),
    // Not part of the public API; the Node serializer does not restore it either.
    cursorHidden: term._core?.coreService?.isCursorHidden ?? null,
  };
}

export async function liveModel(bytes, cols, rows) {
  return extract(await feed(bytes, cols, rows));
}

export async function replayModel(snapshotBytes, cols, rows) {
  return extract(await feed(snapshotBytes, cols, rows));
}

/** What ptyHost.ts sends on late attach (before base64): serialize() of the mirror. */
export async function nodeSnapshot(bytes, cols, rows) {
  const term = await feed(bytes, cols, rows);
  const addon = new SerializeAddon();
  term.loadAddon(addon);
  return addon.serialize();
}

const lineKey = (line) =>
  `${line.wrapped ? '~' : ''}${line.cells.map((c) => `${c.ch}${c.w}${c.attr}`).join('|')}`;

/**
 * Pairs scrollback lines: identical lines are matched by a longest common
 * subsequence, and the lines between two matches are paired in order, so one
 * extra or missing line costs that line and not every line above it.
 * Returns [refLine | undefined, candLine | undefined] pairs, top to bottom.
 */
export function alignLines(ref, cand) {
  const n = ref.length;
  const m = cand.length;
  const a = ref.map(lineKey);
  const b = cand.map(lineKey);
  const lcs = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1));
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      lcs[i][j] = a[i] === b[j] ? lcs[i + 1][j + 1] + 1 : Math.max(lcs[i + 1][j], lcs[i][j + 1]);
    }
  }
  const pairs = [];
  let gapA = [];
  let gapB = [];
  const flush = () => {
    for (let k = 0; k < Math.max(gapA.length, gapB.length); k++) pairs.push([gapA[k], gapB[k]]);
    gapA = [];
    gapB = [];
  };
  let i = 0;
  let j = 0;
  while (i < n || j < m) {
    if (i < n && j < m && a[i] === b[j]) {
      flush();
      pairs.push([ref[i++], cand[j++]]);
    } else if (j >= m || (i < n && lcs[i + 1][j] >= lcs[i][j + 1])) {
      gapA.push(ref[i++]);
    } else {
      gapB.push(cand[j++]);
    }
  }
  flush();
  return pairs;
}

function scoreLine(score, a, b, cols, where) {
  if ((a?.wrapped ?? false) !== (b?.wrapped ?? false)) score.wrapDiffs++;
  for (let x = 0; x < cols; x++) {
    const ca = a?.cells[x] ?? BLANK;
    const cb = b?.cells[x] ?? BLANK;
    if (isBlank(ca) && isBlank(cb)) continue;
    score.cells++;
    const charOk = ca.ch === cb.ch && ca.w === cb.w;
    const attrOk = ca.attr === cb.attr;
    if (charOk) score.charsOk++;
    if (attrOk) score.attrsOk++;
    if ((!charOk || !attrOk) && !score.firstDiff) score.firstDiff = { where, x, ref: ca, cand: cb };
  }
}

/**
 * Cell-by-cell score of cand against ref. The viewport (last `rows` lines) is
 * compared row by row; scrollback lines are paired by alignLines. Only
 * "significant" cells (non-blank on either side) are counted, so an empty
 * screen does not inflate the percentages.
 */
export function scoreModels(ref, cand) {
  const score = { cells: 0, charsOk: 0, attrsOk: 0, wrapDiffs: 0, firstDiff: null };
  const split = (model) => [model.lines.slice(0, -model.rows), model.lines.slice(-model.rows)];
  const [refBack, refView] = split(ref);
  const [candBack, candView] = split(cand);
  refView.forEach((line, y) => scoreLine(score, line, candView[y], ref.cols, `row ${y}`));
  alignLines(refBack, candBack).forEach(([a, b], k) =>
    scoreLine(score, a, b, ref.cols, `scrollback pair ${k}`),
  );
  score.scrollbackLines = [refBack.length, candBack.length];
  score.cursorOk =
    ref.type === cand.type && ref.cursorX === cand.cursorX && ref.cursorY === cand.cursorY;
  score.modesOk = ref.modes === cand.modes && ref.cursorHidden === cand.cursorHidden;
  return score;
}

function buildProbe() {
  const result = spawnSync(
    'cargo',
    [
      'build',
      '--manifest-path',
      'tools/snapshot-probe/Cargo.toml',
      '--bin',
      'snapshot_probe',
      '--message-format=json-render-diagnostics',
    ],
    {
      cwd: path.join(REPO, 'rust'),
      encoding: 'utf-8',
      maxBuffer: 64 * 1024 * 1024,
      stdio: ['ignore', 'pipe', 'inherit'],
    },
  );
  if (result.status !== 0) throw new Error(`cargo build failed (exit ${result.status})`);
  for (const line of result.stdout.split('\n')) {
    if (!line.startsWith('{')) continue;
    const msg = JSON.parse(line);
    if (
      msg.reason === 'compiler-artifact' &&
      msg.target?.name === 'snapshot_probe' &&
      msg.executable
    ) {
      return msg.executable;
    }
  }
  throw new Error('cargo build did not report the snapshot_probe executable');
}

function runProbe(probe, candidate, file, cols, rows) {
  const result = spawnSync(probe, [candidate, String(cols), String(rows), file], {
    maxBuffer: 64 * 1024 * 1024,
  });
  if (result.status !== 0) {
    return { error: `exit ${result.status}: ${String(result.stderr).trim().slice(0, 300)}` };
  }
  return { bytes: result.stdout };
}

const emptyTotal = () => ({
  cells: 0,
  charsOk: 0,
  attrsOk: 0,
  cursorOk: 0,
  checks: 0,
  modesOk: 0,
  errors: 0,
});

function add(total, score) {
  total.cells += score.cells;
  total.charsOk += score.charsOk;
  total.attrsOk += score.attrsOk;
  total.cursorOk += score.cursorOk ? 1 : 0;
  total.modesOk += score.modesOk ? 1 : 0;
  total.checks += 1;
}

/** Scores one terminal pair, and again after leaving the alternate screen. */
async function scorePair(refTerm, candTerm, liveIsAlt) {
  const scores = [{ phase: 'active', ...scoreModels(extract(refTerm), extract(candTerm)) }];
  if (liveIsAlt) {
    await write(refTerm, EXIT_ALT);
    await write(candTerm, EXIT_ALT);
    scores.push({ phase: 'after-alt-exit', ...scoreModels(extract(refTerm), extract(candTerm)) });
  }
  return scores;
}

async function compareFile(file, probe, candidates, report) {
  const { scenario, cols, rows } = parseCorpusName(path.basename(file));
  const bytes = fs.readFileSync(file);
  const liveIsAlt = (await feed(bytes, cols, rows)).buffer.active.type === 'alternate';
  const nodeSnap = Buffer.from(await nodeSnapshot(bytes, cols, rows), 'utf-8');
  const base = await scorePair(
    await feed(bytes, cols, rows),
    await feed(nodeSnap, cols, rows),
    liveIsAlt,
  );
  report('node', 'live', scenario, base);
  for (const candidate of candidates) {
    const out = runProbe(probe, candidate, file, cols, rows);
    if (out.error) {
      report(candidate, 'error', scenario, out.error);
      continue;
    }
    const vsRef = await scorePair(
      await feed(nodeSnap, cols, rows),
      await feed(out.bytes, cols, rows),
      liveIsAlt,
    );
    const vsLive = await scorePair(
      await feed(bytes, cols, rows),
      await feed(out.bytes, cols, rows),
      liveIsAlt,
    );
    report(candidate, 'node', scenario, vsRef);
    report(candidate, 'live', scenario, vsLive);
    report(
      candidate,
      'gate',
      scenario,
      vsRef.map((s, i) => bestOf(s, vsLive[i])),
    );
  }
}

const ratio = (s) => (s.cells === 0 ? 2 : (s.charsOk + s.attrsOk) / s.cells);

/**
 * Gate score of one file: the candidate may reproduce either the live screen or
 * what today's Node snapshot shows (the Node serializer is not exact itself, e.g.
 * it does not restore the alt-screen cursor), so the better of the two counts.
 */
function bestOf(vsNode, vsLive) {
  const best = ratio(vsLive) >= ratio(vsNode) ? vsLive : vsNode;
  return {
    ...best,
    cursorOk: vsNode.cursorOk || vsLive.cursorOk,
    modesOk: vsNode.modesOk || vsLive.modesOk,
  };
}

const pct = (ok, all) => (all === 0 ? '100.00%' : `${((100 * ok) / all).toFixed(2)}%`);

function passes(t) {
  if (t.errors > 0) return false;
  const chars = t.cells === 0 ? 1 : t.charsOk / t.cells;
  const attrs = t.cells === 0 ? 1 : t.attrsOk / t.cells;
  return chars >= GATE.chars && attrs >= GATE.attrs && t.cursorOk === t.checks;
}

function printTable(totals, candidates) {
  const head = ['candidate', 'vs', 'cells', 'chars', 'attrs', 'cursor', 'modes', 'errors', 'gate'];
  const rows = [head];
  for (const name of ['node', ...candidates]) {
    for (const against of name === 'node' ? ['live'] : ['gate', 'node', 'live']) {
      const t = totals.get(`${name}|${against}`) ?? emptyTotal();
      const verdict = passes(t) ? 'PASS' : 'FAIL';
      const gate =
        name === 'node' ? `baseline (${verdict})` : against === 'gate' ? verdict : 'info';
      rows.push([
        name,
        against,
        String(t.cells),
        pct(t.charsOk, t.cells),
        pct(t.attrsOk, t.cells),
        `${t.cursorOk}/${t.checks}`,
        `${t.modesOk}/${t.checks}`,
        String(t.errors),
        gate,
      ]);
    }
  }
  const widths = head.map((_, i) => Math.max(...rows.map((r) => r[i].length)));
  for (const r of rows) console.log(r.map((v, i) => v.padEnd(widths[i])).join('  '));
  console.log(
    `gate: chars ${GATE.chars * 100}%, cursor on every file, attrs >= ${GATE.attrs * 100}%, no probe error;` +
      ' per file the better of "vs node" and "vs live" counts',
  );
}

async function main(argv) {
  const verbose = argv.includes('--verbose');
  const asJson = argv.includes('--json');
  const flag = (name) => {
    const i = argv.indexOf(name);
    return i >= 0 ? argv[i + 1] : undefined;
  };
  const candidates = (flag('--candidates') ?? CANDIDATES.join(',')).split(',');
  const probe = flag('--probe') ?? buildProbe();
  const files = fs
    .readdirSync(CORPUS)
    .filter((f) => f.endsWith('.bin'))
    .sort()
    .map((f) => path.join(CORPUS, f));
  if (files.length === 0)
    throw new Error(`no corpus in ${CORPUS}; run node contract/terminal/record.mjs`);

  const totals = new Map();
  const details = [];
  const report = (name, against, scenario, scores) => {
    const key = `${name}|${against === 'error' ? 'gate' : against}`;
    const total = totals.get(key) ?? emptyTotal();
    totals.set(key, total);
    if (against === 'error') {
      total.errors++;
      details.push({ name, scenario, error: scores });
      return;
    }
    for (const s of scores) {
      add(total, s);
      const clean = s.charsOk === s.cells && s.attrsOk === s.cells && s.cursorOk;
      if (!clean && against !== 'gate') details.push({ name, against, scenario, ...s });
    }
  };
  for (const file of files) await compareFile(file, probe, candidates, report);

  if (asJson) {
    console.log(JSON.stringify({ totals: Object.fromEntries(totals), details }, null, 2));
    return;
  }
  console.log(`corpus: ${files.length} files in ${path.relative(REPO, CORPUS)}`);
  printTable(totals, candidates);
  if (!verbose) return;
  for (const d of details) {
    if (d.error) {
      console.log(`- ${d.name} ${d.scenario}: probe ${d.error}`);
      continue;
    }
    console.log(
      `- ${d.name} vs ${d.against} ${d.scenario} [${d.phase}]: chars ${d.charsOk}/${d.cells} attrs ${d.attrsOk}/${d.cells} cursor ${d.cursorOk ? 'ok' : 'DIFF'} wrapDiffs ${d.wrapDiffs} first ${JSON.stringify(d.firstDiff)}`,
    );
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2)).catch((err) => {
    console.error(err instanceof Error ? err.message : err);
    process.exitCode = 1;
  });
}
