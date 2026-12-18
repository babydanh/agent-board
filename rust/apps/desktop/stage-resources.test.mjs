// node --test rust/apps/desktop/stage-resources.test.mjs
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { isSecretPath } from './stage-resources.mjs';

test('env files and npm credentials are never bundled', () => {
  for (const file of ['.env', '.env.local', 'dist/.env.production', '.npmrc', 'x/.ENV']) {
    assert.equal(isSecretPath(file), true, file);
  }
});

test('board files are bundled', () => {
  for (const file of [
    'dist/cli.js',
    'package.json',
    'dist/environment.js',
    'fleet/git-guard.mjs',
  ]) {
    assert.equal(isSecretPath(file), false, file);
  }
});
