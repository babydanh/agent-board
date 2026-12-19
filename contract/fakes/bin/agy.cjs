'use strict';
/**
 * Fake agy. `models` is the board Library's call: it prints config.models (lines) and exits
 * config.exit. Anything else is a runners call: see _cli.cjs for those config keys.
 */
if (process.argv[2] === 'models') {
  const { start } = require('./_common.cjs');
  const { config } = start('agy');
  process.stdout.write((config.models ?? []).join('\n') + '\n');
  process.exit(config.exit ?? 0);
}
require('./_cli.cjs').play('agy');
