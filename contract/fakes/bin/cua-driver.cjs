'use strict';
// Fake cua-driver: `call get_desktop_state <json>` writes a 1x1 PNG to screenshot_out_file.
const fs = require('node:fs');
const { PNG_1X1_BASE64, start } = require('./_common.cjs');

const { args, config } = start('cua-driver');
if (config.exitCode) {
  process.stderr.write(config.stderr ?? '');
  process.exit(config.exitCode);
}
if (args[0] !== 'call' || args[1] !== 'get_desktop_state') {
  process.stderr.write('fake cua-driver: unsupported call ' + args.join(' ') + '\n');
  process.exit(2);
}
const { screenshot_out_file: out } = JSON.parse(args[2]);
fs.writeFileSync(out, Buffer.from(PNG_1X1_BASE64, 'base64'));
