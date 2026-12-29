import { describe, expect, it } from 'vitest';

import type { Orchestra, OrchestraJob } from '../../core/src/orchestra.js';
import { machineRows } from '../src/company/canvas/machines.js';

const job = (id: string, state: OrchestraJob['state'], machine?: string): OrchestraJob => ({
  id,
  title: id,
  after: [],
  state,
  tail: [],
  ...(machine === undefined ? {} : { machine }),
});

describe('the machines', () => {
  it('counts what runs on each and names what waits for another one', () => {
    const jobs = [
      job('a', 'run'),
      job('b', 'wait'),
      job('c', 'run', 'danh3'),
      job('d', 'wait', 'danh3'),
    ];
    const orchestra = { id: 'o1', jobs } as Orchestra;
    const slot = (machine: string) => ({ machine, on: true, limit: 2 });
    const [home, remote] = machineRows([slot(''), slot('danh3')], [orchestra]);
    expect([home.running, home.waiting]).toEqual([1, []]);
    expect(remote.running).toBe(1);
    expect(remote.waiting).toEqual([{ id: 'o1', jobId: 'd', title: 'd' }]);
  });
});

it('counts the workers at work, not the project that waits for them', () => {
  const orchestras = [
    { id: 'head', role: 'lead', jobs: [{ ...job('a', 'run'), to: 'p' }] },
    { id: 'p', jobs: [{ ...job('b', 'run'), to: 'w' }] },
    { id: 'w', role: 'worker', jobs: [] },
  ] as unknown as Orchestra[];
  const [home] = machineRows([{ machine: '', on: true, limit: 3 }], orchestras);
  expect(home.running).toBe(1);
});

describe('a part on a machine that says nothing', () => {
  it('can be moved, and says it is unknown', () => {
    const lost = { ...job('a', 'run', 'danh3'), reason: 'Chưa rõ: máy đang im lặng' };
    const orchestra = { id: 'o1', jobs: [lost] } as Orchestra;
    const [row] = machineRows([{ machine: 'danh3', on: true, limit: 2 }], [orchestra]);
    expect(row.waiting).toEqual([{ id: 'o1', jobId: 'a', title: 'a', unknown: true }]);
  });

  it('TC-CLOUD-04 can be moved too when it stopped before the machine went silent', () => {
    const reason =
      'Thợ đã dừng lượt mà chưa báo xong, mở phiên đó để trả lời: Xong? · máy đang im lặng';
    const rests = { ...job('a', 'ask', 'danh3'), reason };
    const talks = { ...job('b', 'ask', 'danh3'), reason: 'Thợ đã dừng lượt mà chưa báo xong' };
    const orchestra = { id: 'o1', jobs: [rests, talks] } as Orchestra;
    const [row] = machineRows([{ machine: 'danh3', on: true, limit: 2 }], [orchestra]);
    expect(row.waiting).toEqual([{ id: 'o1', jobId: 'a', title: 'a', unknown: true }]);
  });
});
