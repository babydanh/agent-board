import { afterEach, describe, expect, it, vi } from 'vitest';

import { TRANSPORT_STATE_CONNECTED } from '../../core/src/constants.js';
import type { CompanyClient } from '../src/company/companyClient.js';
import { fleetStore } from '../src/company/fleet/fleetClient.js';
import { ledgerStore } from '../src/company/ledger/ledgerClient.js';
import { projectStore } from '../src/company/projects/projectClient.js';
import { useCompanyTransport } from '../src/company/useCompanyTransport.js';

// The hook is one effect; it runs at once here, without a page.
vi.mock('react', async (original) => ({
  ...(await original<typeof import('react')>()),
  useEffect: (effect: () => () => void) => {
    stop = effect();
  },
}));
vi.mock('../src/transport/index.js', () => ({
  transport: {
    state: 'connecting',
    onMessage: () => () => {},
    onStateChange: (listener: typeof changed) => {
      changed = listener;
      return () => {};
    },
    send: () => {},
  },
}));
vi.mock('../src/company/ledger/ledgerClient.js', () => ({
  ledgerStore: { connect: () => {}, accept: () => {} },
}));
let stop: () => void;
let changed: ((state: typeof TRANSPORT_STATE_CONNECTED) => void) | undefined;

describe('useCompanyTransport', () => {
  afterEach(() => {
    stop();
    vi.restoreAllMocks();
  });

  it('asks every store again once the socket opens, since what was asked before it was lost', () => {
    const client = { connect: vi.fn(), accept: vi.fn() };
    const asks = [
      client.connect,
      vi.spyOn(projectStore, 'requestTree').mockReturnValue(''),
      vi.spyOn(ledgerStore, 'connect').mockImplementation(() => {}),
      vi.spyOn(fleetStore, 'connect').mockImplementation(() => {}),
    ];
    useCompanyTransport(client as unknown as CompanyClient);
    changed?.(TRANSPORT_STATE_CONNECTED);
    expect(asks.map((ask) => ask.mock.calls.length)).toEqual([2, 2, 2, 2]);
  });
});
