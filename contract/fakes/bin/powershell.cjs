'use strict';
// Fake powershell.exe for the reaper's process-memory probe (Get-CimInstance Win32_Process):
// prints the configured process list as compressed JSON. Nothing else is supported.
const { start } = require('./_common.cjs');

const { args, config } = start('powershell');
if (!args.join(' ').includes('Get-CimInstance Win32_Process')) {
  process.stderr.write('fake powershell: unsupported command\n');
  process.exit(2);
}
const processes = config.processes ?? [];
process.stdout.write(
  JSON.stringify(
    processes.map((p) => ({
      ProcessId: p.pid,
      ParentProcessId: p.ppid,
      WorkingSetSize: p.rssBytes,
    })),
  ),
);
