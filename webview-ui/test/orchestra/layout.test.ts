import { describe, expect, it } from 'vitest';

import type { OrchestraJob } from '../../../core/src/orchestra.js';
import { fitZoom, layoutJobs, NODE_WIDTH } from '../../src/orchestra/layout.js';
import { job } from './support.js';

const STAGE = { width: 1376, height: 824 };
const heights = (jobs: OrchestraJob[], h = 62) => new Map(jobs.map((j) => [j.id, h]));
const lay = (jobs: OrchestraJob[], stage = STAGE, h = 62) =>
  layoutJobs({ jobs, heights: heights(jobs, h), leadHeight: 170, stage });

function overlaps(jobs: OrchestraJob[], result: ReturnType<typeof lay>, h = 62): string[] {
  const boxes = jobs.map((j) => ({ id: j.id, ...result.nodes.get(j.id)! }));
  return boxes.flatMap((a, i) =>
    boxes
      .slice(i + 1)
      .filter((b) => Math.abs(a.x - b.x) < NODE_WIDTH && Math.abs(a.y - b.y) < h)
      .map((b) => `${a.id}/${b.id}`),
  );
}

describe('canvas layout', () => {
  it('puts a job right of everything it follows, in start order within a column', () => {
    const jobs = [job('a'), job('b'), job('c'), job('d', ['a', 'b', 'c']), job('e', ['d'])];
    const { nodes, edges, lead } = lay(jobs);
    const at = (id: string) => nodes.get(id)!;
    expect([at('a').x, at('b').x, at('c').x]).toEqual([280, 280, 280]);
    expect(at('d').x).toBe(624);
    expect(at('e').x).toBe(968);
    expect(at('a').y).toBeLessThan(at('b').y);
    expect(at('b').y).toBeLessThan(at('c').y);
    // One edge from the conductor per first job, one per "after".
    expect(edges.map((e) => `${e.from ?? ''}>${e.to}`)).toEqual([
      '>a',
      '>b',
      '>c',
      'a>d',
      'b>d',
      'c>d',
      'd>e',
    ]);
    // An edge leaves the middle of the right side and enters the middle of the left side.
    expect(edges[3].d.startsWith(`M${280 + NODE_WIDTH} ${at('a').y + 31}`)).toBe(true);
    expect(edges[3].d.endsWith(`${at('d').x} ${at('d').y + 31}`)).toBe(true);
    expect(lead.x).toBe(0);
  });

  it('survives an unknown or circular "after"', () => {
    const jobs = [job('a', ['gone']), job('b', ['c']), job('c', ['b']), job('d', ['d'])];
    const { nodes, edges } = lay(jobs);
    expect(nodes.size).toBe(4);
    expect(overlaps(jobs, { nodes } as ReturnType<typeof lay>)).toEqual([]);
    expect(edges.every((e) => !e.d.includes('NaN'))).toBe(true);
  });

  const cases: [string, OrchestraJob[]][] = [
    ['40 separate jobs', Array.from({ length: 40 }, (_, i) => job(`s${i}`))],
    ['a chain of 40', Array.from({ length: 40 }, (_, i) => job(`c${i}`, i ? [`c${i - 1}`] : []))],
    [
      'ten turns of three and a check',
      Array.from({ length: 40 }, (_, i) =>
        i % 4 === 3 ? job(`t${i}`, [`t${i - 1}`, `t${i - 2}`, `t${i - 3}`]) : job(`t${i}`),
      ),
    ],
  ];
  it.each(cases)('keeps %s readable at fit, without overlap', (_name, jobs) => {
    const result = lay(jobs);
    expect(overlaps(jobs, result)).toEqual([]);
    // Far titles are 20px: they must not fall under 11px on a 1440x900 window.
    expect(20 * fitZoom(result, STAGE)).toBeGreaterThanOrEqual(11);
  });

  it('keeps every job where it was when only the state of a job changes', () => {
    const jobs = cases[2][1];
    const before = lay(jobs);
    const after = lay(jobs.map((j) => ({ ...j, state: 'done' as const })));
    expect(after.nodes).toEqual(before.nodes);
  });

  it('keeps its wrap while that is still nearly the best one', () => {
    const jobs = cases[0][1];
    const first = lay(jobs);
    const taller = new Map(jobs.map((j, i) => [j.id, i === 5 ? 82 : 62]));
    const next = layoutJobs({
      jobs,
      heights: taller,
      leadHeight: 170,
      stage: STAGE,
      wrap: first.wrap,
    });
    expect(next.wrap).toEqual(first.wrap);
  });

  it('does not rearrange while the user holds the canvas', () => {
    const jobs = cases[0][1];
    const { wrap } = lay(jobs);
    const input = { jobs, heights: heights(jobs, 300), leadHeight: 170, stage: STAGE, wrap };
    expect(layoutJobs({ ...input, holdWrap: true }).wrap).toEqual(wrap);
    expect(layoutJobs(input).wrap).not.toEqual(wrap);
  });

  it('is one column without edges on a phone', () => {
    const jobs = [job('b', ['a']), job('a')];
    const { nodes, edges, width } = lay(jobs, { width: 375, height: 600 });
    expect(nodes.get('a')!.y).toBeLessThan(nodes.get('b')!.y);
    expect(nodes.get('a')!.x).toBe(nodes.get('b')!.x);
    expect(edges).toEqual([]);
    expect(width).toBe(NODE_WIDTH);
  });
});
