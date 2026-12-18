#!/usr/bin/env node
// Stages the resources the desktop app bundles (task 1.5) into the gitignored
// src-tauri/gen/stage folder, before `cargo tauri build`:
//   node/node(.exe)          this Node executable
//   board/<package files>    the files `npm pack` would publish (dist/, ...),
//                            package.json and the repo's package-lock.json
//   board/node_modules/      production dependencies installed by `npm ci`
//                            from that lockfile, so versions and overrides
//                            match the tested tree
// Needs a built dist/ (node esbuild.js --production && npm run build:webview).
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, '../../..');
const stage = path.join(here, 'src-tauri', 'gen', 'stage');
const nodeName = process.platform === 'win32' ? 'node.exe' : 'node';

/** Files that must never be bundled: env files and npm credentials. */
export function isSecretPath(relative) {
  const name = path.basename(relative).toLowerCase();
  return name === '.env' || name.startsWith('.env.') || name === '.npmrc';
}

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

/** The files `npm pack` would publish, relative to the repo. */
function packedFiles() {
  // --ignore-scripts: prepack would rebuild everything; dist/ is already built.
  const packed = JSON.parse(npm(['pack', '--dry-run', '--json', '--ignore-scripts'], repo));
  return packed[0].files.map((entry) => entry.path);
}

function copyInto(dir, relative) {
  const target = path.join(dir, relative);
  fs.mkdirSync(path.dirname(target), { recursive: true });
  fs.copyFileSync(path.join(repo, relative), target);
}

/** The PTY modules load prebuilt binaries; fail early when none fits this OS. */
function requirePrebuiltPty(board) {
  const target = process.platform + '-' + process.arch;
  const candidates = [
    path.join(board, 'node_modules', '@lydell', 'node-pty-' + target),
    path.join(board, 'node_modules', 'node-pty', 'prebuilds', target),
  ];
  if (!candidates.some((candidate) => fs.existsSync(candidate))) {
    throw new Error('no prebuilt PTY binary for ' + target + ' in ' + board);
  }
}

function main() {
  for (const required of ['dist/cli.js', 'dist/webview/index.html', 'package-lock.json']) {
    if (!fs.existsSync(path.join(repo, required))) {
      throw new Error(
        required + ' missing: run `node esbuild.js --production && npm run build:webview` first',
      );
    }
  }
  const files = packedFiles();
  const secrets = files.filter(isSecretPath);
  if (secrets.length > 0) throw new Error('refusing to bundle secrets: ' + secrets.join(', '));

  fs.rmSync(stage, { recursive: true, force: true });
  const board = path.join(stage, 'board');
  fs.mkdirSync(path.join(stage, 'node'), { recursive: true });
  fs.mkdirSync(board, { recursive: true });
  fs.copyFileSync(process.execPath, path.join(stage, 'node', nodeName));
  for (const relative of [...files, 'package-lock.json']) copyInto(board, relative);

  // --ignore-scripts: node-pty and @lydell/node-pty load prebuilt binaries
  // (checked below), and the repo's own prepare script must not run here.
  // --workspaces=false: the lockfile also lists the repo workspaces (server,
  // webview-ui, contract); the board needs only the root package's deps.
  npm(
    ['ci', '--omit=dev', '--ignore-scripts', '--workspaces=false', '--no-audit', '--no-fund'],
    board,
  );
  requirePrebuiltPty(board);

  const leaked = fs.readdirSync(stage, { recursive: true }).map(String).filter(isSecretPath);
  if (leaked.length > 0) throw new Error('staged secrets: ' + leaked.join(', '));
  const cli = path.join(board, 'dist', 'cli.js');
  if (!fs.existsSync(cli)) throw new Error('staging failed: ' + cli + ' missing');
  console.log('staged ' + stage + ' (node ' + process.version + ')');
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main();
}
