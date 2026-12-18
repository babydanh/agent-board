'use strict';
/**
 * Shared by every fake program: its argv, its scripted config and the call log.
 * CONTRACT_FAKES_STATE holds <name>.json (optional config written by the test)
 * and calls.jsonl (one line per call). Fakes never touch anything else.
 */
const fs = require('node:fs');
const path = require('node:path');

/** A valid 1x1 PNG: what the fake screen capture returns. */
const PNG_1X1_BASE64 =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';

function stateDir() {
  const dir = process.env.CONTRACT_FAKES_STATE;
  if (!dir) throw new Error('CONTRACT_FAKES_STATE is not set');
  return dir;
}

/** Records this call and returns its argv and config (an empty object when none was written). */
function start(name) {
  const args = process.argv.slice(2);
  fs.appendFileSync(path.join(stateDir(), 'calls.jsonl'), JSON.stringify({ name, args }) + '\n');
  let config = {};
  try {
    config = JSON.parse(fs.readFileSync(path.join(stateDir(), name + '.json'), 'utf8'));
  } catch {
    // No config: the fake's default behaviour.
  }
  return { args, config };
}

module.exports = { PNG_1X1_BASE64, start };
