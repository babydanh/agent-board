import { defineConfig } from 'vitest/config';

// Each test file boots its own board process, so the generous timeouts cover a
// cold start on a loaded CI runner rather than any single slow request.
export default defineConfig({
  test: {
    include: ['tests/**/*.test.ts'],
    testTimeout: 30_000,
    hookTimeout: 60_000,
    maxWorkers: 3,
  },
});
