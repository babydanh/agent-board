'use strict';
/**
 * Fake claude. The board Library calls `auth status --json` and `mcp list`; config keys:
 * authStatus (the JSON object printed), authExit (exit code of auth status), mcpList (the lines
 * printed), mcpExit (exit code of mcp list), sleepMs (delay before `mcp list` answers), stderr
 * (printed on a non-zero exit). Launched by the board's terminal (`--session-id <uuid>` without
 * `-p`) it is a small interactive program: it prints `fake claude ready` (once the file named by
 * the config key readyFile exists, when there is one), answers each typed
 * line with `fake claude heard [<line>]` and ends with exit code 0 on `/exit`. Every other call
 * (runs, turns and the runners' bare `auth status` probe) is a runners call: see _cli.cjs for
 * those config keys.
 */
const fs = require('node:fs');

const args = process.argv.slice(2);
const [command, sub, flag] = args;
const libraryAuth = command === 'auth' && sub === 'status' && flag === '--json';
const libraryMcp = command === 'mcp' && sub === 'list';
const terminal = args.includes('--session-id') && !args.includes('-p');

/** The interactive session the board's terminal runs (task 3.5a contract). */
function interactive(readyFile) {
  const ready = () => process.stdout.write('fake claude ready\r\n');
  if (readyFile === undefined) ready();
  else {
    const poll = setInterval(() => {
      if (!fs.existsSync(readyFile)) return;
      clearInterval(poll);
      ready();
    }, 20);
  }
  let pending = '';
  process.stdin.setEncoding('utf8');
  process.stdin.on('data', (chunk) => {
    pending += chunk;
    const lines = pending.split(/\r\n|\r|\n/);
    pending = lines.pop();
    for (const line of lines) {
      if (line === '') continue;
      if (line === '/exit') {
        process.stdout.write('fake claude bye\r\n');
        process.exit(0);
      }
      process.stdout.write('fake claude heard [' + line + ']\r\n');
    }
  });
}

function library(config) {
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
}

if (libraryAuth || libraryMcp || terminal) {
  const { config } = require('./_common.cjs').start('claude');
  if (terminal) interactive(config.readyFile);
  else library(config);
} else {
  require('./_cli.cjs').play('claude');
}
