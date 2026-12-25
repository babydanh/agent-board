import { execFileSync } from 'node:child_process';

import { describe, expect, it } from 'vitest';

/** Windows and macOS read `a.ts` and `A.tsx` as one module: the build there fails (TS1149). */
describe('source file names', () => {
  it('differ by more than their case, whatever their extension', () => {
    const files = execFileSync('git', ['ls-files', '--cached', '--others', '--exclude-standard'], {
      cwd: new URL('../..', import.meta.url),
      encoding: 'utf8',
      maxBuffer: 1 << 26,
    }).split('\n');
    const seen = new Map<string, string>();
    const clashes: string[] = [];
    for (const file of files.filter((one) => /\.[cm]?[jt]sx?$/.test(one))) {
      const name = file.replace(/(\.d)?\.[cm]?[jt]sx?$/, '');
      const before = seen.get(name.toLowerCase());
      if (before !== undefined && before !== name) clashes.push(`${before} ~ ${name}`);
      seen.set(name.toLowerCase(), name);
    }
    expect(clashes).toEqual([]);
  });
});
