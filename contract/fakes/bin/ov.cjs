'use strict';
/**
 * Fake ov (OpenViking CLI) for the board Library: `find --help` prints a help text that offers
 * `--output json`, `find <query> -n 10 [--output json]` prints config.find (a JSON value, or the
 * lines of config.findLines when it is absent) and exits config.exit. config.noJson drops the
 * option from the help text.
 */
const { start } = require('./_common.cjs');

const { args, config } = start('ov');
if (args[0] === 'find' && args[1] === '--help') {
  process.stdout.write(config.noJson ? 'Usage: ov find <query> -n <count>\n' : 'Usage: ov find <query> -n <count> --output json\n');
  process.exit(0);
}
if (args[0] === 'find') {
  if (config.find !== undefined) process.stdout.write(JSON.stringify(config.find) + '\n');
  else process.stdout.write((config.findLines ?? []).join('\n') + '\n');
  process.exit(config.exit ?? 0);
}
process.stderr.write('fake ov: unsupported arguments ' + args.join(' ') + '\n');
process.exit(2);
