import { describe, expect, it } from 'vitest';

import {
  CloudControl,
  type CloudControlDeps,
  type InstaboxResult,
} from '../src/fleet/cloudControl.js';
import { cooldownUntil } from '../src/fleet/machineCooldown.js';
import type { PtySessionManager } from '../src/terminal/ptySessionManager.js';

// What `instabox start` answers during the forced rest after 8 hours of running (captured 02/11/2026).
const COOLING = {
  code: 1,
  stdout: '',
  stderr:
    'instabox: error machine_cooldown: machine is cooling down until 2026-11-02T09:36:51Z [request req_x]\nretry after 838s\n',
};

function fakeCloud(wakeAnswer: InstaboxResult) {
  const spawned: string[][] = [];
  const deps: CloudControlDeps = {
    listConfigHomes: async () => ['/config'],
    run: async (args) =>
      args[0] === 'ls' ? { code: 0, stdout: '[{"name":"danh"}]', stderr: '' } : wakeAnswer,
    launcher: { file: 'instabox', args: [] },
    now: () => 1_000,
    forward: async () => ({ localPort: 40_001, alive: () => true, stop: () => undefined }),
  };
  const ptyManager = {
    has: () => false,
    create: (options: { args: string[] }) => {
      spawned.push(options.args);
    },
  } as unknown as PtySessionManager;
  return { cloud: new CloudControl(deps), ptyManager, spawned };
}

describe('cooldownUntil (TC-CLOUDTERM-05)', () => {
  it('reads when the forced rest ends from what instabox answered', () => {
    expect(cooldownUntil(COOLING.stderr)?.toISOString()).toBe('2026-11-02T09:36:51.000Z');
  });

  it('finds nothing in other failures', () => {
    expect(cooldownUntil('instabox: error network: connection refused')).toBeNull();
    expect(cooldownUntil('')).toBeNull();
  });
});

describe('CloudControl.openTerminal on a resting machine (TC-CLOUDTERM-06)', () => {
  it('says until when the machine rests instead of starting an ssh that can only fail', async () => {
    const { cloud, ptyManager, spawned } = fakeCloud(COOLING);
    const until = new Date('2026-11-02T09:36:51Z').toLocaleTimeString('vi-VN', {
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    });

    const opening = cloud.openTerminal(ptyManager, 'danh', 'heloo-74pr');

    await expect(opening).rejects.toMatchObject({ code: 'failed' });
    await expect(opening).rejects.toThrow(`Máy danh đang bị InstaBox cho nghỉ tới ${until}`);
    expect(spawned).toEqual([]);
  });

  it('still attaches when waking failed for another reason: ssh decides, as before', async () => {
    const { cloud, ptyManager, spawned } = fakeCloud({
      code: 1,
      stdout: '',
      stderr: 'instabox: error network: timeout',
    });

    await expect(cloud.openTerminal(ptyManager, 'danh', 'heloo-74pr')).resolves.toBeTypeOf(
      'number',
    );
    expect(spawned).toHaveLength(1);
    expect(spawned[0]).toEqual(
      expect.arrayContaining(['ssh', 'danh', 'tmux', 'attach', '-t', 'heloo-74pr']),
    );
  });

  it('attaches a running machine', async () => {
    const { cloud, ptyManager, spawned } = fakeCloud({ code: 0, stdout: '', stderr: '' });

    await expect(cloud.openTerminal(ptyManager, 'danh', 'heloo-74pr')).resolves.toBeTypeOf(
      'number',
    );
    expect(spawned).toHaveLength(1);
  });
});
