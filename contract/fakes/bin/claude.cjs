'use strict';
/**
 * Fake claude for the board Library: `auth status --json` and `mcp list`. Config keys:
 * authStatus (the JSON object printed), authExit (exit code of auth status), mcpList (the lines
 * printed), mcpExit (exit code of mcp list), sleepMs (delay before `mcp list` answers), stderr
 * (printed on a non-zero exit).
 */
const { start } = require('./_common.cjs');

const { args, config } = start('claude');
const [command, sub] = args;

function answer(stdout, exitCode) {
  process.stdout.write(stdout);
  if (exitCode) process.stderr.write(config.stderr ?? 'fake claude failed\n');
  process.exit(exitCode ?? 0);
}

if (command === 'auth' && sub === 'status') {
  const status = config.authStatus ?? { loggedIn: false };
  answer(JSON.stringify(status) + '\n', config.authExit);
}
if (command === 'mcp' && sub === 'list') {
  setTimeout(() => answer((config.mcpList ?? []).join('\n') + '\n', config.mcpExit), config.sleepMs ?? 0);
} else {
  process.stderr.write('fake claude: unsupported arguments ' + args.join(' ') + '\n');
  process.exit(2);
}
