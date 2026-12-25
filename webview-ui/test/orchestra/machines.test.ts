import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { FEATURES } from '../../src/orchestra/features.js';
import { MachineList, PlanCard, WorkLine } from '../../src/orchestra/machines/views.js';

const render = <P extends object>(part: (props: P) => React.ReactNode, props: P) =>
  renderToStaticMarkup(createElement(part, props));

describe('the cloud machines of a conductor', () => {
  it('are a tab of its panel', () => {
    expect(FEATURES.machines.conductorTab?.label).toBe('Cloud');
  });

  it('are listed with their state, and an empty list says why', () => {
    const markup = render(MachineList, {
      machines: {
        machines: [
          { machine: 'danh3', state: 'awake', sessions: 2 },
          { machine: 'danh4', state: 'asleep', sessions: 0 },
        ],
      },
      chosen: 'danh4',
      onChoose: () => {},
    });
    expect(markup).toContain('danh3 · thức · 2 việc');
    expect(markup).toMatch(/aria-pressed="true"[^>]*>danh4 · ngủ/);
    const none = { machines: { machines: [], trouble: 'Chưa cài InstaBox' }, onChoose: () => {} };
    expect(render(MachineList, none)).toContain('Chưa cài InstaBox');
  });

  it('asks once, naming the machine, the branch and what stays behind', () => {
    const markup = render(PlanCard, {
      plan: {
        planId: 'p1',
        machine: 'danh3',
        repo: 'sporto',
        branch: 'fix/roster',
        commits: 2,
        uncommitted: 3,
        back: 'cloud/danh3-orch-o1-1',
      },
      busy: false,
      onYes: () => {},
      onNo: () => {},
    });
    const shownWords = ['danh3', 'sporto', 'fix/roster', 'cloud/danh3-orch-o1-1', '2 commit'];
    for (const shown of [...shownWords, '3 tệp chưa commit']) {
      expect(markup).toContain(shown);
    }
    expect(markup.match(/<button/g)).toHaveLength(2);
  });

  it('says where given work stands', () => {
    const work = {
      machine: 'danh3',
      branch: 'fix/roster',
      state: 'asking' as const,
      tail: [],
      question: 'Chạy tiếp?',
    };
    const markup = render(WorkLine, { work });
    expect(markup).toContain('danh3');
    expect(markup).toContain('đang hỏi');
    expect(markup).toContain('Chạy tiếp?');
  });
});
