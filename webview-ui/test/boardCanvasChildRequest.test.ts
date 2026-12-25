import { describe, expect, it, vi } from 'vitest';

import type { OrchestraJob } from '../../core/src/orchestra.js';
import { childRequest } from '../src/company/canvas/childRequest.js';

const job = (more: Partial<OrchestraJob>): OrchestraJob => ({
  id: 'j1',
  title: 't',
  after: [],
  state: 'wait',
  tail: [],
  ...more,
});

function client() {
  return {
    send: vi.fn(() => Promise.resolve({ ok: true as const })),
    request: vi.fn(() => Promise.resolve({ ok: true as const, data: null })),
  };
}

describe("a press on a child's card", () => {
  it('agrees to exactly the branch the card showed', async () => {
    const made = client();
    await childRequest(made as never, 'o1', job({ consent: 'cloud/danh4-x' }), 'push');
    expect(made.request).toHaveBeenCalledWith('route.allow', {
      id: 'o1',
      jobId: 'j1',
      branch: 'cloud/danh4-x',
    });
  });

  it('answers the question it showed, and nothing once that is gone', async () => {
    const made = client();
    const ask = { id: 'a1', kind: 'permission' as const, text: '', options: [], multi: false };
    await childRequest(made as never, 'o1', job({ state: 'ask', ask }), 'deny');
    await childRequest(made as never, 'o1', job({}), 'allow');
    expect(made.send).toHaveBeenCalledTimes(1);
    expect(made.send).toHaveBeenCalledWith({
      type: 'answer',
      id: 'o1',
      askId: 'a1',
      values: ['deny'],
    });
  });

  it('brings a failed one home only when asked to', async () => {
    const made = client();
    await childRequest(made as never, 'o1', job({ state: 'failed' }), 'home');
    await childRequest(made as never, 'o1', job({ state: 'failed' }), 'continue');
    expect(made.send.mock.calls).toEqual([
      [{ type: 'continueJob', id: 'o1', jobId: 'j1', home: true }],
      [{ type: 'continueJob', id: 'o1', jobId: 'j1' }],
    ]);
  });
});
