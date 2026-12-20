// The fake InstaBox CLI (design §12b.5): what the board's cloud control runs through
// PIXEL_AGENTS_INSTABOX. Every call is logged to <FAKE_INSTABOX_STATE>/instabox-calls.jsonl
// (argv, the account home relative to HOME, stdin); the answer comes from the first rule of
// instabox.json whose `args` prefix and `contains` text match, else exit 0 with no output.
// `ssh` prints one line and stays until its terminal goes (or a rule's `exitMs` passes);
// `port-forward` serves HTTP on the local port until it is killed. Nothing here reaches a network beyond 127.0.0.1.
import * as fs from 'node:fs';
import * as http from 'node:http';
import * as path from 'node:path';

const args = process.argv.slice(2);
const state = process.env.FAKE_INSTABOX_STATE ?? '';
const home = process.env.USERPROFILE || process.env.HOME || '';
const xdg = process.env.XDG_CONFIG_HOME ?? '';
const account = path.relative(home, xdg).split(path.sep).join('/');

async function readStdin() {
  if (process.stdin.isTTY) return '';
  const chunks = [];
  for await (const chunk of process.stdin) chunks.push(chunk);
  return Buffer.concat(chunks).toString('utf8');
}

function config() {
  try {
    return JSON.parse(fs.readFileSync(path.join(state, 'instabox.json'), 'utf8'));
  } catch {
    return {};
  }
}

function log(stdin) {
  fs.appendFileSync(
    path.join(state, 'instabox-calls.jsonl'),
    JSON.stringify({ args, account, stdin }) + '\n',
  );
}

/** The first rule whose `args` prefix and `contains` text match. */
function ruleFor(stdin) {
  const joined = args.join(' ');
  return (config().rules ?? []).find(
    (candidate) =>
      (candidate.args ?? []).every((value, index) => args[index] === value) &&
      (candidate.contains === undefined ||
        joined.includes(candidate.contains) ||
        stdin.includes(candidate.contains)),
  );
}

if (args[0] === 'ssh') {
  log('');
  process.stdout.write('fake ssh ' + args.slice(1).join(' ') + '\r\n');
  setTimeout(() => process.exit(0), ruleFor('')?.exitMs ?? 60_000);
} else if (args[0] === 'port-forward') {
  log('');
  const port = Number(String(args[2] ?? '').split(':')[0]);
  http.createServer((_request, response) => response.end('fake lavish')).listen(port, '127.0.0.1');
  // Gone by itself too: a host killed outright cannot stop the tree it started.
  setTimeout(() => process.exit(0), 60_000);
} else {
  const stdin = args.includes('--stdin') ? await readStdin() : '';
  log(stdin);
  const rule = ruleFor(stdin);
  // A slow machine: the answer comes after delayMs.
  if (rule?.delayMs) await new Promise((resolve) => setTimeout(resolve, rule.delayMs));
  if (rule?.stdout) process.stdout.write(rule.stdout);
  if (rule?.stderr) process.stderr.write(rule.stderr);
  process.exitCode = rule?.code ?? 0;
}
