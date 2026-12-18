// Tests for the terminal snapshot comparator (task 2.1). Run: node --test contract/terminal/compare.test.mjs
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { liveModel, nodeSnapshot, parseCorpusName, replayModel, scoreModels } from './compare.mjs';

const bytes = (s) => Buffer.from(s, 'utf-8');

test('identical screens score 100% chars, 100% attributes and a matching cursor', async () => {
  const a = await liveModel(bytes('\x1b[31mred\x1b[0m plain\r\nnext'), 20, 5);
  const b = await liveModel(bytes('\x1b[31mred\x1b[0m plain\r\nnext'), 20, 5);

  const score = scoreModels(a, b);

  assert.deepEqual(
    {
      chars: score.charsOk === score.cells,
      attrs: score.attrsOk === score.cells,
      cursor: score.cursorOk,
    },
    { chars: true, attrs: true, cursor: true },
  );
});

test('a colour difference lowers the attribute score but not the char score', async () => {
  const ref = await liveModel(bytes('\x1b[31mA'), 10, 3);
  const cand = await liveModel(bytes('\x1b[32mA'), 10, 3);

  const score = scoreModels(ref, cand);

  assert.deepEqual(
    { chars: score.charsOk, attrs: score.attrsOk, cells: score.cells },
    { chars: 1, attrs: 0, cells: 1 },
  );
});

test('a different cursor position is reported as a cursor mismatch', async () => {
  const ref = await liveModel(bytes('abc'), 10, 3);
  const cand = await liveModel(bytes('abc\x1b[1;1H'), 10, 3);

  assert.equal(scoreModels(ref, cand).cursorOk, false);
});

test('a missing scrollback line counts its cells as char mismatches', async () => {
  const lines = Array.from({ length: 6 }, (_, i) => `line${i}`).join('\r\n');
  const ref = await liveModel(bytes(lines), 10, 3);
  const cand = await liveModel(bytes(lines.split('\r\n').slice(1).join('\r\n')), 10, 3);

  const score = scoreModels(ref, cand);

  assert.equal(score.charsOk, score.cells - 'line0'.length);
});

test('one extra scrollback line costs only that line, not every line above it', async () => {
  const lines = Array.from({ length: 12 }, (_, i) => `line${i}`);
  const ref = await liveModel(bytes(lines.join('\r\n')), 10, 3);
  const withExtra = [...lines.slice(0, 6), 'extra', ...lines.slice(6)];
  const cand = await liveModel(bytes(withExtra.join('\r\n')), 10, 3);

  const score = scoreModels(ref, cand);

  assert.equal(score.cells - score.charsOk, 'extra'.length);
});

test('SGR 31 and SGR 38;5;1 paint the same palette slot and compare equal', async () => {
  const ref = await liveModel(bytes('\x1b[31mA'), 10, 3);
  const cand = await liveModel(bytes('\x1b[38;5;1mA'), 10, 3);

  assert.equal(scoreModels(ref, cand).attrsOk, 1);
});

test('the Node serializer replayed into a fresh terminal reproduces a plain coloured screen', async () => {
  const stream = bytes('\x1b[1;34mbold blue\x1b[0m\r\n\x1b[48;5;202mbg\x1b[0m tail');
  const live = await liveModel(stream, 30, 4);
  const replay = await replayModel(bytes(await nodeSnapshot(stream, 30, 4)), 30, 4);

  const score = scoreModels(live, replay);

  assert.deepEqual(
    {
      chars: score.charsOk === score.cells,
      attrs: score.attrsOk === score.cells,
      cursor: score.cursorOk,
    },
    { chars: true, attrs: true, cursor: true },
  );
});

test('corpus file names carry the scenario and the geometry', () => {
  assert.deepEqual(parseCorpusName('alt-screen.conpty.120x30.bin'), {
    scenario: 'alt-screen.conpty',
    cols: 120,
    rows: 30,
  });
});
