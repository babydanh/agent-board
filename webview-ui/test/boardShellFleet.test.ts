import { describe, expect, it } from 'vitest';

import { fleetEvery } from '../src/company/constants.js';

describe('how often the machines are asked about', () => {
  it('is once a minute unless the Cloud page shows them', () => {
    expect(fleetEvery('board')).toBe(60_000);
    expect(fleetEvery('ledger')).toBe(60_000);
    expect(fleetEvery('cloud')).toBe(15_000);
  });
});
