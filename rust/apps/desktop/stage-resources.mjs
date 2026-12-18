#!/usr/bin/env node
// Stages the resources the desktop app bundles (task 1.5) into the gitignored
// src-tauri/gen/stage folder, before `cargo tauri build`:
//   node/node(.exe)                         this Node executable
//   board/node_modules/pixel-agents/...     the npm package, installed with its
//                                           production dependencies (fastify,
//                                           node-pty, ...) exactly as npx would
// Needs a built dist/ (node esbuild.js --production && npm run build:webview).
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, '../../..');
const stage = path.join(here, 'src-tauri', 'gen', 'stage');
const nodeName = process.platform === 'win32' ? 'node.exe' : 'node';

function npmCli() {
  const bin = path.dirname(process.execPath);
  const candidates = [
    path.join(bin, 'node_modules', 'npm', 'bin', 'npm-cli.js'),
    path.join(bin, '..', 'lib', 'node_modules', 'npm', 'bin', 'npm-cli.js'),
  ];
  const found = candidates.find((candidate) => fs.existsSync(candidate));
  if (!found) throw new Error('npm-cli.js not found next to ' + process.execPath);
  return found;
}

// argv only, no shell.
function npm(args, cwd) {
  return execFileSync(process.execPath, [npmCli(), ...args], { cwd, encoding: 'utf8' });
}

for (const required of ['dist/cli.js', 'dist/webview/index.html']) {
  if (!fs.existsSync(path.join(repo, required))) {
    throw new Error(
      required + ' missing: run `node esbuild.js --production && npm run build:webview` first',
    );
  }
}

fs.rmSync(stage, { recursive: true, force: true });
fs.mkdirSync(path.join(stage, 'node'), { recursive: true });
fs.mkdirSync(path.join(stage, 'board'), { recursive: true });
fs.copyFileSync(process.execPath, path.join(stage, 'node', nodeName));

const packDir = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-stage-'));
try {
  // --ignore-scripts: prepack would rebuild everything; dist/ is already built.
  const packed = JSON.parse(
    npm(['pack', '--json', '--ignore-scripts', '--pack-destination', packDir], repo),
  );
  const tarball = path.join(packDir, packed[0].filename);
  npm(
    [
      'install',
      '--omit=dev',
      '--no-audit',
      '--no-fund',
      '--no-package-lock',
      '--prefix',
      path.join(stage, 'board'),
      tarball,
    ],
    repo,
  );
} finally {
  fs.rmSync(packDir, { recursive: true, force: true });
}

const cli = path.join(stage, 'board', 'node_modules', 'pixel-agents', 'dist', 'cli.js');
if (!fs.existsSync(cli)) throw new Error('staging failed: ' + cli + ' missing');
console.log('staged ' + stage + ' (node ' + process.version + ')');
