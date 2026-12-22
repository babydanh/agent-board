'use strict';
/**
 * Fake python for the ledger's helper scripts (~/.omp/scripts/*.py). The
 * script is never run: the fake answers by its file name. Config keys:
 * who (exitCode, stderr), overlap (the JSON printed), toolUsage (exitCode).
 */
const path = require('node:path');
const { start } = require('./_common.cjs');

const { args, config } = start('python');
const script = path.basename(args[0] ?? '');

function answer(spec, stdout) {
  process.stdout.write(stdout ?? '');
  process.stderr.write(spec?.stderr ?? '');
  process.exit(spec?.exitCode ?? 0);
}

if (script === 'who.py') answer(config.who);
if (script === 'overlap.py') {
  const overlap = config.overlap ?? {
    complete: true,
    base: 'origin/main',
    lanes: [],
    pairs: [],
    main: [],
    pending: [],
  };
  answer(undefined, JSON.stringify(overlap));
}
if (script === 'tool-usage.py') answer(config.toolUsage);
process.stderr.write('fake python: unsupported script ' + script + '\n');
process.exit(2);
