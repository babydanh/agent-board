import { afterEach, describe, expect, it, vi } from 'vitest';

import { lavishOfSession, openPendingTab } from '../src/company/fleet/cloudLavish.js';

const sessions = [
  { key: 'a', file: '/data/home/wt/backend-xep-san/.lavish/plan.html' },
  { key: 'b', file: '/data/home/wt/xep-san/web/.lavish/plan.html' },
  { key: 'c', file: '/data/home/wt/web-xep-san-2/.lavish/plan.html' },
  { key: 'd', file: '/data/home/Backend/.lavish/plan.html' },
  { key: 'e', file: '/data/home/wt/other/.lavish/plan.html' },
];

describe('lavishOfSession', () => {
  it('picks the Lavish files under the session worktree, single-repo or all-repos layout', () => {
    expect(lavishOfSession(sessions, 'xep-san').map((s) => s.key)).toEqual(['a', 'b']);
  });

  it('does not pick a session whose slug only ends the same way', () => {
    expect(lavishOfSession(sessions, 'san')).toEqual([]);
    expect(lavishOfSession(sessions, 'xep-san-2').map((s) => s.key)).toEqual(['c']);
  });

  it('picks the Lavish files of a session started by hand in a checkout named like it (case-insensitive)', () => {
    expect(lavishOfSession(sessions, 'backend').map((s) => s.key)).toEqual(['d']);
    const byHand = [{ key: 'f', file: '/data/home/Auto3Dvideo/.lavish/redesign.html' }];
    expect(lavishOfSession(byHand, 'auto3dvideo').map((s) => s.key)).toEqual(['f']);
  });

  it('does not match a checkout folder that only starts like the session, or a worktree of another task', () => {
    const files = [
      { key: 'g', file: '/data/home/Auto3Dvideo-old/.lavish/plan.html' },
      { key: 'h', file: '/data/home/wt/auto3dvideo-x/.lavish/plan.html' },
    ];
    expect(lavishOfSession(files, 'auto3dvideo')).toEqual([]);
  });

  it('returns nothing when the machine has no Lavish', () => {
    expect(lavishOfSession(undefined, 'xep-san')).toEqual([]);
  });

  // TC-LAVISH-CWD-01: a task on any repository folder is `/data/home/wt/<folder>-<slug>`; the folder is not only backend/web/app.
  it('picks the Lavish files under the session cwd when the worktree is named after any repository folder', () => {
    const files = [
      { key: 'i', file: '/data/home/wt/chungkhoan-pha32-engine/.lavish/app-dong-tien.html' },
      { key: 'j', file: '/data/home/wt/chungkhoan-pha32-engine-old/.lavish/plan.html' },
    ];
    expect(lavishOfSession(files, 'pha32-engine')).toEqual([]);
    expect(
      lavishOfSession(files, 'pha32-engine', '/data/home/wt/chungkhoan-pha32-engine').map(
        (s) => s.key,
      ),
    ).toEqual(['i']);
  });

  it('ignores a cwd that is only a shared base folder, which would claim every file on the machine', () => {
    expect(lavishOfSession(sessions, 'xep-san', '/data/home').map((s) => s.key)).toEqual([
      'a',
      'b',
    ]);
    expect(lavishOfSession(sessions, 'zzz', '/data/home/wt/')).toEqual([]);
    expect(lavishOfSession(sessions, 'zzz', '/')).toEqual([]);
  });
});

describe('openPendingTab', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('opens no tab in the desktop app, whose window sends an address to the browser but has no tabs', () => {
    const open = vi.fn(() => ({ document: { body: {} } }));
    vi.stubGlobal('window', { open });
    expect(openPendingTab()).not.toBeNull();
    vi.stubGlobal('window', { open, isTauri: true });
    expect(openPendingTab()).toBeNull();
    expect(open).toHaveBeenCalledTimes(1);
  });
});
