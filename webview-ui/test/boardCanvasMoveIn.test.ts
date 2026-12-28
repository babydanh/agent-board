import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraOpenSession } from '../../core/src/orchestra.js';
import { MoveList } from '../src/company/canvas/MoveIn.js';
import { firstTicked, nextStep, places } from '../src/company/canvas/moveInList.js';

const session = (
  sessionId: string,
  state: OrchestraOpenSession['state'] = 'idle',
  folder = 'V:\\shop',
  into?: string,
): OrchestraOpenSession => ({ sessionId, title: 'Sửa giỏ hàng', folder, state, into });

describe('moving terminals into the board (TC-MOVE-03)', () => {
  it('ticks what belongs to a project, not one with a command running nor a stranger', () => {
    const items = [
      session('a'),
      session('busy', 'busy'),
      session('serving', 'command'),
      session('stranger', 'idle', 'V:\\else'),
    ];
    expect([...firstTicked(items, ['v:/shop'])]).toEqual(['a', 'busy']);
  });

  it('gives the blank tile to the first of a folder and a tile of its own to the next', () => {
    const items = [
      session('a', 'idle', 'V:/shop', 'Shop'),
      session('b', 'idle', 'V:/shop', 'Shop'),
    ];
    expect(places(items)).toEqual(['vào ô Shop', 'ô riêng']);
  });

  it('waits for the turn to end, and never stops a command unasked', () => {
    expect(nextStep(session('a', 'busy'), false)).toBe('wait');
    expect(nextStep(session('a', 'asks'), true)).toBe('wait');
    expect(nextStep(session('a', 'command'), false)).toBe('wait');
    expect(nextStep(session('a', 'command'), true)).toBe('move');
    expect(nextStep(session('a'), false)).toBe('move');
    expect(nextStep(undefined, false)).toBe('gone');
  });

  it('says what each does and that a command would stop', () => {
    const html = renderToStaticMarkup(
      createElement(MoveList, {
        items: [session('a', 'busy'), session('b', 'command')],
        ticked: new Set(['a']),
        waiting: new Set(['a']),
        onTick: () => {},
      }),
    );
    expect(html).toContain('Chờ xong lượt');
    expect(html).toContain('lệnh đang chạy sẽ tắt');
    expect(html.match(/checked=""/g)).toHaveLength(1);
    expect(html.match(/disabled=""/g)).toHaveLength(1);
  });
});
