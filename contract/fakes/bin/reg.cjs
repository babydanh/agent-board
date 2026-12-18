'use strict';
// Fake reg.exe: the queried value never exists, so the board finds no key in the registry.
const { start } = require('./_common.cjs');

start('reg');
process.stderr.write('ERROR: The system was unable to find the specified registry key or value.\n');
process.exit(1);
