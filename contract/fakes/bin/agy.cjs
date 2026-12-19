'use strict';
/** Fake agy for the board Library: `models` prints config.models (lines) and exits config.exit. */
const { start } = require('./_common.cjs');

const { args, config } = start('agy');
if (args[0] === 'models') {
  process.stdout.write((config.models ?? []).join('\n') + '\n');
  process.exit(config.exit ?? 0);
}
process.stderr.write('fake agy: unsupported arguments ' + args.join(' ') + '\n');
process.exit(2);
