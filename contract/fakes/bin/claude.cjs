'use strict';
/**
 * Fake claude for the board Library: `auth status --json` and `mcp list`; launched by the board's
 * terminal (`--session-id <uuid>`) it is a small interactive program: it prints
 * `fake claude ready`, answers each typed line with `fake claude heard [<line>]` and ends with
 * exit code 0 on `/exit`. Config keys:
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
/** The interactive session the board's terminal runs (task 3.5a contract). */
function interactive() {
  process.stdout.write('fake claude ready\r\n');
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

if (args.includes('--session-id')) {
  interactive();
} else if (command === 'mcp' && sub === 'list') {
  setTimeout(() => answer((config.mcpList ?? []).join('\n') + '\n', config.mcpExit), config.sleepMs ?? 0);
} else {
  process.stderr.write('fake claude: unsupported arguments ' + args.join(' ') + '\n');
  process.exit(2);
}
