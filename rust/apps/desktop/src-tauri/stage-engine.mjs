// Before `cargo tauri build --config tauri.bundle.json`: builds the pages, the scripts the engine
// starts and the Board engine, and puts the engine where the bundler takes it from.
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const repository = join(here, '../../../..');
const run = (program, args, cwd) => execFileSync(program, args, { cwd, stdio: 'inherit' });

const vite = join(repository, 'node_modules/vite/bin/vite.js');
const page = join(repository, 'webview-ui');
run(process.execPath, ['esbuild.js', '--production'], repository);
run(process.execPath, [vite, 'build'], page);
run(process.execPath, [vite, 'build', '--mode', 'orchestra'], page);
run('cargo', ['build', '--release', '--locked', '-p', 'pa-cli', '--bin', 'pixel-agents'], here);

const read = (program, args) => execFileSync(program, args, { cwd: here, encoding: 'utf8' });
const target = JSON.parse(
  read('cargo', ['metadata', '--no-deps', '--format-version', '1']),
).target_directory;
const triple = /host: (\S+)/.exec(read('rustc', ['-vV']))[1];
const suffix = process.platform === 'win32' ? '.exe' : '';
mkdirSync(join(here, 'binaries'), { recursive: true });
copyFileSync(
  join(target, 'release', `pixel-agents${suffix}`),
  join(here, 'binaries', `pixel-agents-${triple}${suffix}`),
);
