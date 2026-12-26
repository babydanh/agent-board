import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra } from '../../core/src/orchestra.js';
import { conductorItem } from '../src/company/canvas/canvasModel.js';
import { sessionFaceShape } from '../src/company/projects/projectTreeView.js';
import { SessionFace } from '../src/company/projects/SessionFace.js';

const drawn = (props: Parameters<typeof SessionFace>[0]) =>
  renderToStaticMarkup(createElement(SessionFace, props));

describe('a flat face', () => {
  it('is one plain shape and two eyes: no gradient, mouth, crown or mark', () => {
    const html = drawn({ mood: 'work', hue: 200 });
    expect(html).toContain('<svg');
    expect(html).toContain('session-face__eyes');
    expect(html).not.toMatch(/gradient|<image|session-face__mark/);
  });

  it('takes its shape from the role, and a name always gives the same one', () => {
    expect(sessionFaceShape('Backend')).toBe('square');
    expect(sessionFaceShape('Web')).toBe('round');
    expect(sessionFaceShape('App')).toBe('arch');
    expect(sessionFaceShape('Kiểm thử')).toBe('hex');
    expect(sessionFaceShape('Backend 2')).toBe('square');
    expect(sessionFaceShape('Salesbot')).toBe(sessionFaceShape('Salesbot'));
    const body = (shape: 'square' | 'arch') => drawn({ mood: 'idle', hue: 1, shape });
    expect(body('square')).not.toBe(body('arch'));
  });

  it('says its state with its eyes', () => {
    const eyes = (mood: 'sleep' | 'work' | 'waiting' | 'error' | 'done' | 'idle') =>
      drawn({ mood, hue: 1 });
    const all = (['sleep', 'work', 'waiting', 'error', 'done'] as const).map((mood) =>
      eyes(mood).replace(/ data-mood="[a-z]+"/, ''),
    );
    expect(new Set(all).size).toBe(all.length);
  });

  it('paints the head of all in cream', () => {
    expect(drawn({ mood: 'idle', hue: 1, variant: 'head' })).toContain('session-face--head');
  });
});

describe('colour is the project, shape is the role', () => {
  const conductor = (over: Partial<Orchestra>): Orchestra => ({
    id: 'o2',
    name: 'Giải đấu',
    folder: '/w',
    look: 0,
    state: 'idle',
    jobs: [],
    chat: [],
    ...over,
  });

  it('gives a worker the colour of its project and the shape of its role', () => {
    const project = conductorItem(conductor({}), null);
    const worker = conductorItem(
      conductor({ id: 'o3', name: 'Backend', role: 'worker', parent: 'o2' }),
      null,
    );
    expect(worker.face.hue).toBe(project.face.hue);
    expect(worker.face.shape).toBe('square');
    expect(conductorItem(conductor({ role: 'lead' }), null).face.head).toBe(true);
  });
});
