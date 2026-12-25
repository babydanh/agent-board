import { describe, expect, it } from 'vitest';

import type { Orchestra, OrchestraJob } from '../../core/src/orchestra.js';
import { machineRows } from '../src/company/canvas/machines.js';

const job = (id: string, machine: string | undefined, branch?: string): OrchestraJob =>
  ({ id, title: id, state: 'run', after: [], machine, branch }) as unknown as OrchestraJob;

const rows = (jobs: OrchestraJob[]) =>
  machineRows(
    [
      { machine: '', on: true, limit: 3 },
      { machine: 'danh', on: true, limit: 2 },
    ],
    [{ id: 'o1', jobs } as unknown as Orchestra],
  );

describe('the load of a machine', () => {
  it('counts the parts that run one after the other in one session once', () => {
    const [, there] = rows([
      job('a', 'danh', 'cloud/x-1'),
      job('b', 'danh', 'cloud/x-1'),
      job('c', 'danh', 'cloud/x-2'),
    ]);
    expect(there.running).toBe(2);
  });

  it('counts every child of this computer, branch or not', () => {
    const [home] = rows([job('a', undefined, 'main'), job('b', undefined, 'main')]);
    expect(home.running).toBe(2);
  });
});
