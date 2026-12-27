import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraPlanPart, OrchestraRoutePreview } from '../../core/src/orchestra.js';
import { PlanView } from '../src/company/canvas/PlanView.js';

const part = (jobId: string, title: string, after: string[] = []): OrchestraPlanPart => ({
  jobId,
  title,
  after,
  files: [],
  heavy: false,
  home: false,
  task: `việc của ${title}`,
});

const preview: OrchestraRoutePreview = {
  planId: 'p1',
  machines: ['danh'],
  commits: 0,
  uncommitted: 0,
  groups: [
    { jobIds: ['j1'], reason: 'Máy này còn chỗ' },
    {
      jobIds: ['j2'],
      machine: 'danh',
      reason: 'Việc nặng',
      branch: 'orch/a',
      back: 'cloud/danh-a',
    },
  ],
};

const markup = (omp = false, shown = preview) =>
  renderToStaticMarkup(
    createElement(PlanView, {
      id: 'o1',
      name: 'Họa Mi',
      goal: 'Bán được trên điện thoại',
      project: 'agent-board',
      parts: [part('j1', 'Giao diện'), part('j2', 'Viết test', ['j1'])],
      preview: shown,
      omp,
      machines: {},
      models: {},
      busy: false,
      ready: true,
      error: '',
      onMachine: () => {},
      onModel: () => {},
      onDrop: () => {},
      onRun: () => {},
      onDiscard: () => {},
      onClose: () => {},
    }),
  );

describe('the plan beside the canvas', () => {
  it('says first what the conductor understood is wanted', () => {
    expect(markup()).toContain('Bán được trên điện thoại');
  });

  it('says a sleeping machine that was picked will be woken', () => {
    expect(markup(false, { ...preview, asleep: ['danh'] })).toContain(
      'danh đang ngủ, sẽ đánh thức',
    );
    expect(markup()).not.toContain('đánh thức');
  });

  it('says what a machine the app did not pick lacks', () => {
    const lacking = { danh3: 'chưa có kho agent-board', danh4: 'đĩa còn dưới 1 GB' };
    const html = markup(false, { ...preview, lacking });
    expect(html).toContain('danh3: chưa có kho agent-board');
    expect(html).toContain('danh4: đĩa còn dưới 1 GB');
    expect(markup()).not.toContain('cv-plan-lacking');
  });

  it('lists every part with its number, its reason or what it follows, and a way out', () => {
    const html = markup();
    expect(html).toContain('2 con, agent-board');
    expect(html).toContain('Máy này còn chỗ');
    expect(html).toContain('sau Giao diện');
    expect(html).toContain('aria-label="Bỏ việc Viết test"');
    expect(html).toContain('aria-label="Đóng kế hoạch"');
    expect(html).toContain('>Chạy 2 con<');
  });

  it('says which machine was picked for each, and offers its model', () => {
    const html = markup();
    expect(html).toContain('Tự chọn: danh');
    expect(html).toContain('Tự chọn: Máy nhà');
    expect(html).toContain('>Haiku<');
    expect(markup(true)).not.toContain('>Haiku<');
  });

  it('shows what leaves this computer, and exactly which branches', () => {
    const html = markup();
    expect(html).toContain('việc của Viết test');
    expect(html).not.toContain('việc của Giao diện');
    expect(html).toContain('orch/a, cloud/danh-a');
  });
});

it('shows before the press what proves a part done, and one that cuts in', () => {
  const html = renderToStaticMarkup(
    createElement(PlanView, {
      id: 'o1',
      name: 'Họa Mi',
      project: 'agent-board',
      parts: [
        { ...part('j1', 'Giao diện'), done: 'nút chạy', check: 'npm test', join: 'urgent' },
        { ...part('j2', 'Viết test'), join: 'add' },
      ],
      preview,
      omp: false,
      machines: {},
      models: {},
      busy: false,
      ready: true,
      error: '',
      onMachine: () => {},
      onModel: () => {},
      onDrop: () => {},
      onRun: () => {},
      onDiscard: () => {},
      onClose: () => {},
    }),
  );
  expect(html).toContain('Xong khi: nút chạy');
  expect(html).toContain('<code>npm test</code>');
  expect(html).toContain('Chen vào việc đang làm');
  expect(html).toContain('Thêm vào việc đang làm');
});
