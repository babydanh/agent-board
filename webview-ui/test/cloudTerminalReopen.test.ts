import { describe, expect, it } from 'vitest';

import type { ClientMessage, ServerMessage } from '../../core/src/messages.js';
import {
  CLOUD_TERMINAL_RETRY_DELAYS_MS,
  CLOUD_TERMINAL_STABLE_MS,
  isRecoverableEnd,
  planReconnect,
  resetReconnects,
} from '../src/company/fleet/cloudTerminalReopen.js';
import { createFleetStore } from '../src/company/fleet/fleetStore.js';

const GONE = { kind: 'closed', code: 4004 } as const;
const LOST = { kind: 'exited', exitCode: 255 } as const;

describe('isRecoverableEnd (TC-CLOUDTERM-01)', () => {
  it('treats a terminal the board lost (4004) and an ssh that lost its connection (255) as fixable by attaching again', () => {
    expect(isRecoverableEnd(GONE)).toBe(true);
    expect(isRecoverableEnd(LOST)).toBe(true);
  });

  it('leaves other ends alone: a dropped board socket, the reader leaving tmux (0), a tmux session that is gone (1)', () => {
    expect(isRecoverableEnd({ kind: 'closed', code: 1006 })).toBe(false);
    expect(isRecoverableEnd({ kind: 'closed', code: 1000 })).toBe(false);
    expect(isRecoverableEnd({ kind: 'exited', exitCode: 0 })).toBe(false);
    expect(isRecoverableEnd({ kind: 'exited', exitCode: 1 })).toBe(false);
  });
});

describe('planReconnect (TC-CLOUDTERM-03)', () => {
  const useAllTries = (terminalId: number): void => {
    CLOUD_TERMINAL_RETRY_DELAYS_MS.forEach(() => planReconnect(terminalId, LOST, 0));
  };

  it('waits longer before each try and gives up after the last, although every reopen mounts a new view', () => {
    const waits = CLOUD_TERMINAL_RETRY_DELAYS_MS.map(() => planReconnect(51, LOST, 0));
    expect(waits).toEqual([...CLOUD_TERMINAL_RETRY_DELAYS_MS]);
    expect(waits[0]).toBe(0);
    expect(waits.every((wait, i) => i === 0 || (wait ?? 0) > (waits[i - 1] ?? 0))).toBe(true);
    expect(planReconnect(51, LOST, 0)).toBeNull();
  });

  it('does not retry an end a reconnect cannot fix, and spends no try on it', () => {
    expect(planReconnect(52, { kind: 'exited', exitCode: 0 }, 0)).toBeNull();
    expect(planReconnect(52, LOST, 0)).toBe(CLOUD_TERMINAL_RETRY_DELAYS_MS[0]);
  });

  it('gives a terminal that stayed up a full set of tries again, but not one that died at once (a machine InstaBox keeps cooling down)', () => {
    useAllTries(53);
    // ssh printed its refusal and ended within seconds: still the same failure, no new tries.
    expect(planReconnect(53, LOST, 5_000)).toBeNull();
    expect(planReconnect(53, LOST, CLOUD_TERMINAL_STABLE_MS)).toBe(
      CLOUD_TERMINAL_RETRY_DELAYS_MS[0],
    );
  });

  it('counts tries per terminal, so one dying session does not use up another one', () => {
    useAllTries(54);
    expect(planReconnect(54, LOST, 0)).toBeNull();
    expect(planReconnect(55, LOST, 0)).toBe(CLOUD_TERMINAL_RETRY_DELAYS_MS[0]);
  });

  it('starts over after the reader asks to reconnect', () => {
    useAllTries(56);
    resetReconnects(56);
    expect(planReconnect(56, LOST, 0)).toBe(CLOUD_TERMINAL_RETRY_DELAYS_MS[0]);
  });
});

describe('fleetStore.reopenTerminal (TC-CLOUDTERM-02)', () => {
  function attachedStore() {
    const sent: ClientMessage[] = [];
    const queue = ['t1', 't2'];
    const store = createFleetStore({
      send: (message) => sent.push(message),
      newRequestId: () => queue.shift() ?? 'x',
    });
    store.openTerminal('danh', 'heloo-74pr');
    store.accept({ type: 'fleetTerminalOpened', requestId: 't1', terminalId: 7 });
    return { store, sent };
  }

  it('drops the dead terminal and asks the board for a new one on the same machine and session', () => {
    const { store, sent } = attachedStore();
    expect(store.getSnapshot().terminal?.terminalId).toBe(7);

    store.reopenTerminal();

    expect(store.getSnapshot().terminal).toBeNull();
    expect(sent.at(-1)).toMatchObject({
      type: 'fleetTerminalOpen',
      machine: 'danh',
      session: 'heloo-74pr',
    });
    expect(store.getSnapshot().action?.kind).toBe('terminal');
  });

  it('keeps the terminal while another action holds the lock, then reopens it as soon as that action ends', () => {
    const { store, sent } = attachedStore();
    store.wakeMachine('danh');
    const before = sent.length;

    store.reopenTerminal();

    expect(store.getSnapshot().terminal?.terminalId).toBe(7);
    expect(sent).toHaveLength(before);

    store.accept({
      type: 'fleetCommandResult',
      requestId: 't2',
      ok: true,
      code: 'success',
    } as ServerMessage);

    // A finished wake also refreshes the machine list; the reopen is among what was sent, not necessarily last.
    const opens = sent.slice(before).filter((message) => message.type === 'fleetTerminalOpen');
    expect(opens).toEqual([expect.objectContaining({ machine: 'danh', session: 'heloo-74pr' })]);
    expect(store.getSnapshot().terminal).toBeNull();
    expect(store.getSnapshot().action?.kind).toBe('terminal');
  });

  it('forgets a waiting reopen when the reader closes the terminal before the other action ends', () => {
    const { store, sent } = attachedStore();
    store.wakeMachine('danh');
    store.reopenTerminal();
    store.closeTerminal();
    const before = sent.length;

    store.accept({
      type: 'fleetCommandResult',
      requestId: 't2',
      ok: true,
      code: 'success',
    } as ServerMessage);

    expect(sent.slice(before).filter((message) => message.type === 'fleetTerminalOpen')).toEqual(
      [],
    );
    expect(store.getSnapshot().terminal).toBeNull();
  });

  it('does nothing when no terminal is attached', () => {
    const sent: ClientMessage[] = [];
    const store = createFleetStore({
      send: (message) => sent.push(message),
      newRequestId: () => 'x',
    });

    store.reopenTerminal();

    expect(sent).toEqual([]);
  });
});
