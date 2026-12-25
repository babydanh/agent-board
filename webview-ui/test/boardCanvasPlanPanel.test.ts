import { describe, expect, it } from 'vitest';

import type { Orchestra, OrchestraRoutePreview } from '../../core/src/orchestra.js';
import { pressedMachines, pushLine, withReasons } from '../src/company/canvas/planRows.js';

const preview: OrchestraRoutePreview = {
  planId: 'p1',
  machines: ['danh3'],
  commits: 0,
  uncommitted: 0,
  groups: [
    { jobIds: ['j1', 'j2'], reason: 'r' },
    { jobIds: ['j3'], machine: 'danh3', reason: 'r', branch: 'orch/a', back: 'cloud/danh3-a' },
  ],
};

describe('the press of a plan', () => {
  it('names the machine of every part as it was shown', () => {
    expect(pressedMachines(preview)).toEqual({ j1: '', j2: '', j3: 'danh3' });
  });

  it('says exactly which branches it pushes', () => {
    expect(pushLine(preview)).toBe('Chạy sẽ đẩy 2 nhánh: orch/a, cloud/danh3-a. Không đụng main.');
    expect(pushLine({ ...preview, groups: [preview.groups[0]] })).toBe(
      'Không đẩy gì ra ngoài máy này.',
    );
  });
});

describe('the cards of a waiting plan', () => {
  const of = (id: string, planId: string, ...reasons: (string | undefined)[]) =>
    ({
      id,
      plan: { planId },
      jobs: reasons.map((reason, at) => ({ id: `j${at + 1}`, reason })),
    }) as unknown as Orchestra;
  const why = { planId: 'p1', of: { j1: 'còn chỗ', j2: 'nặng' } };

  it('says where each part would go and why, before the press', () => {
    const [planned, other] = withReasons(
      [of('a', 'p1', undefined, 'Bạn chọn'), of('b', 'p2', undefined)],
      why,
    );
    expect(planned?.jobs.map((job) => job.reason)).toEqual(['còn chỗ', 'Bạn chọn']);
    expect(other?.jobs[0]?.reason).toBeUndefined();
  });

  it('leaves everything as it is while nothing was answered', () => {
    const all = [of('a', 'p1', undefined)];
    expect(withReasons(all, null)).toBe(all);
  });
});
