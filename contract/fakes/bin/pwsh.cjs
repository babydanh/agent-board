'use strict';
// Fake pwsh for the folder picker: prints the configured "chosen" folder (nothing = cancel),
// or fails with the configured exit code. It never opens a window.
const { start } = require('./_common.cjs');

const { config } = start('pwsh');
process.stdout.write(config.stdout ?? '');
process.stderr.write(config.stderr ?? '');
process.exit(config.exitCode ?? 0);
