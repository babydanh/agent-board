'use strict';
/**
 * Fake claude. The board Library calls `auth status --json` and `mcp list`; config keys:
 * authStatus (the JSON object printed), authExit (exit code of auth status), mcpList (the lines
 * printed), mcpExit (exit code of mcp list), sleepMs (delay before `mcp list` answers), stderr
 * (printed on a non-zero exit). Every other call (runs, turns and the runners' bare
 * `auth status` probe) is a runners call: see _cli.cjs for those config keys.
 */
const [command, sub, flag] = process.argv.slice(2);
const libraryAuth = command === 'auth' && sub === 'status' && flag === '--json';
const libraryMcp = command === 'mcp' && sub === 'list';

if (libraryAuth || libraryMcp) {
  const { start } = require('./_common.cjs');
  const { config } = start('claude');
  const answer = (stdout, exitCode) => {
    process.stdout.write(stdout);
    if (exitCode) process.stderr.write(config.stderr ?? 'fake claude failed\n');
    process.exit(exitCode ?? 0);
  };
  if (libraryAuth) {
    answer(JSON.stringify(config.authStatus ?? { loggedIn: false }) + '\n', config.authExit);
  } else {
    setTimeout(
      () => answer((config.mcpList ?? []).join('\n') + '\n', config.mcpExit),
      config.sleepMs ?? 0,
    );
  }
} else {
  require('./_cli.cjs').play('claude');
}
