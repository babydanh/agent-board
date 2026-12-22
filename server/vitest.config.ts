import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

import { defineConfig } from 'vitest/config';

process.env['ALLURE_LABEL_epic'] ??= 'server';
// A board a test starts (dist/cli.js, the Rust host) scans only an empty folder with its local git
// guard: never the operator's repos, whose first scan runs `--fetch --backup` (a push of every
// unpushed head).
process.env['PIXEL_AGENTS_GIT_GUARD_ROOTS'] = fs.mkdtempSync(
  path.join(os.tmpdir(), 'pa-git-guard-roots-'),
);

export default defineConfig({
  test: {
    maxWorkers: 4,
    globals: true,
    testTimeout: 10_000,
    include: ['__tests__/**/*.test.ts'],
    setupFiles: ['allure-vitest/setup'],
    reporters: [
      'default',
      [
        'allure-vitest/reporter',
        {
          resultsDir: '../allure-results/server',
        },
      ],
    ],
  },
});
