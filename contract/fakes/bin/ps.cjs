'use strict';
// Fake POSIX ps for the reaper's process-memory probe (ps -A -o pid= -o ppid= -o rss=):
// prints the configured processes, rss in KiB, one per line.
const { start } = require('./_common.cjs');

const { config } = start('ps');
for (const p of config.processes ?? []) {
  process.stdout.write(`${p.pid} ${p.ppid} ${Math.round(p.rssBytes / 1024)}\n`);
}
