import { describe, expect, it } from 'vitest';

import type { Orchestra, OrchestraRoutePreview } from '../../core/src/orchestra.js';
import { covers, previewKey } from '../src/company/canvas/planRows.js';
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

describe('when the plan panel asks again where the parts would run', () => {
  const plan = { planId: 'p', parts: [{ jobId: 'a' }, { jobId: 'b' }] };

  it('asks again when the line to the engine reopens after a preview was lost', () => {
    expect(previewKey(plan, 'auto', 'lost')).not.toBe(previewKey(plan, 'auto', 'open'));
  });

  it('asks again when a part is taken out or where work runs changes', () => {
    const fewer = { planId: 'p', parts: [{ jobId: 'a' }] };
    expect(previewKey(fewer, 'auto', 'open')).not.toBe(previewKey(plan, 'auto', 'open'));
    expect(previewKey(plan, 'home', 'open')).not.toBe(previewKey(plan, 'auto', 'open'));
  });
});

describe('which preview a press may cover', () => {
  const plan = { planId: 'p', parts: [{ jobId: 'a' }, { jobId: 'b' }] };
  const shown = (planId: string, jobIds: string[]) => ({ planId, groups: [{ jobIds }] });

  it('covers only a preview of the plan and the parts on screen', () => {
    expect(covers(shown('p', ['b', 'a']), plan)).toBe(true);
    expect(covers(shown('q', ['a', 'b']), plan)).toBe(false);
    expect(covers(shown('p', ['a']), plan)).toBe(false);
    expect(covers(shown('p', ['a', 'c']), plan)).toBe(false);
  });
});
