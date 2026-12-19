'use strict';
/**
 * Shared behaviour of the fake claude, agy and omp-leader command lines (the runners' contract
 * tests). Scripted by <name>.json in CONTRACT_FAKES_STATE (see _common.cjs); the prompt is read from
 * stdin, or from the @file argument omp print mode takes. Config keys:
 *   lines        stdout lines, in order; {sleepMs} items pause between them
 *   stdout       raw text printed after the lines
 *   stderr       text printed on stderr
 *   echo         the answer is a JSON report of what this call saw (prompt, cwd, the --mcp-config
 *                file's content and mode), in the dialect of the program and its output format
 *   exit         exit code (default 0)
 *   sleepMs / sleepBeforeMs   pause after the output / before it
 *   hold         never exit on its own (until the tree is killed)
 *   spawnChild   start a long-lived child first
 *   pidFile      where {self, child} pids are written, once started
 *   auth, authExit, authSleepMs   what "claude auth status" prints, its exit code and delay
 */
const fs = require('node:fs');
const { spawn } = require('node:child_process');
const { start } = require('./_common.cjs');

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function readStdin() {
  return new Promise((resolve) => {
    let data = '';
    process.stdin.setEncoding('utf8');
    process.stdin.on('data', (chunk) => (data += chunk));
    process.stdin.on('end', () => resolve(data));
    process.stdin.on('error', () => resolve(data));
  });
}

function say(line) {
  process.stdout.write(line + '\n');
}

function mcpReport(args) {
  const at = args.indexOf('--mcp-config');
  const file = at === -1 ? undefined : args[at + 1];
  if (file === undefined) return { file: null };
  let content = null;
  let mode = null;
  try {
    content = fs.readFileSync(file, 'utf8');
    mode = process.platform === 'win32' ? null : fs.statSync(file).mode & 0o777;
  } catch {
    // Reported as missing.
  }
  return { file, content, mode };
}

async function promptOf(args) {
  const at = args.find((arg) => arg.startsWith('@'));
  if (at === undefined) return readStdin();
  try {
    return fs.readFileSync(at.slice(1), 'utf8');
  } catch {
    return null;
  }
}

/** The final answer line of this program's output dialect. */
function answerLine(name, args, text) {
  if (name === 'omp-leader') {
    return JSON.stringify({
      type: 'agent_end',
      messages: [{ role: 'assistant', content: [{ type: 'text', text }] }],
    });
  }
  if (name === 'agy') {
    const result = { status: 'SUCCESS', response: text };
    return JSON.stringify(args.includes('stream-json') ? { event: 'result', result } : result);
  }
  return JSON.stringify({ type: 'result', is_error: false, subtype: 'success', result: text });
}

async function play(name) {
  const { args, config } = start(name);
  if (name === 'claude' && args[0] === 'auth' && args[1] === 'status') {
    await sleep(config.authSleepMs ?? 0);
    say(JSON.stringify(config.auth ?? { loggedIn: true, authMethod: 'claude.ai' }));
    process.exitCode = config.authExit ?? 0;
    return;
  }
  const prompt = await promptOf(args);
  await sleep(config.sleepBeforeMs ?? 0);
  if (config.pidFile) {
    let child;
    if (config.spawnChild) {
      child = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 120000)'], { stdio: 'ignore' });
      child.unref();
    }
    fs.writeFileSync(
      config.pidFile,
      JSON.stringify({ self: process.pid, child: child?.pid ?? null }),
    );
  }
  for (const line of config.lines ?? []) {
    if (typeof line === 'string') say(line);
    else await sleep(line.sleepMs);
  }
  if (config.echo) {
    const report = { prompt, cwd: process.cwd(), mcp: mcpReport(args) };
    say(answerLine(name, args, JSON.stringify(report)));
  }
  if (config.stdout) process.stdout.write(config.stdout);
  if (config.stderr) process.stderr.write(config.stderr);
  await sleep(config.sleepMs ?? 0);
  if (config.hold) {
    setInterval(() => {}, 1000);
    return;
  }
  process.exitCode = config.exit ?? 0;
}

module.exports = { play };
