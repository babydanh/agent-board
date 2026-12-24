import { describe, expect, it } from 'vitest';

import type { OrchestraRoutePreview } from '../../core/src/orchestra.js';
import { pressedMachines, pushLine } from '../src/company/canvas/planPanel.js';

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
