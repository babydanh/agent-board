import { describe, expect, it } from 'vitest';

import type { Orchestra, OrchestraChatItem } from '../../core/src/orchestra.js';
import { lastAsked, whatItIs } from '../src/company/canvas/roles.js';

const said = (...texts: string[]): OrchestraChatItem[] =>
  texts.map((text, at) => ({ id: `c${at}`, at, kind: 'user', text }));
const one = (more: Partial<Orchestra>): Orchestra => ({
  id: 'o1',
  name: 'Salesbot',
  folder: 'V:/salesbot-admin',
  look: 0,
  state: 'idle',
  jobs: [],
  chat: [],
  ...more,
});

describe('TC-ROLE-01 a tile says what it is and what it was last asked', () => {
  it('tells the head, a conductor and a session moved in apart', () => {
    expect(whatItIs('head', one({}))).toBe('Nhận việc của bạn, giao cho từng dự án');
    expect(whatItIs('lead', one({}))).toBe('Lo dự án salesbot-admin, chia việc cho thợ');
    expect(whatItIs('peer', one({ name: 'Salesbot 2' }), 'Salesbot')).toBe(
      'Cmd bạn đưa vào, làm riêng với Salesbot',
    );
  });
  it('gives the last thing asked that says something', () => {
    const chat = said('Tìm phiên\nquét câu hỏi', 'Chạy', 'tiếp', 'A', 'ok');
    expect(lastAsked(one({ chat }))).toBe('Tìm phiên quét câu hỏi');
  });
  it('leaves out what the program wrote itself', () => {
    const chat = said('sửa lỗi radar', 'This session is being continued from a previous one');
    expect(lastAsked(one({ chat }))).toBe('sửa lỗi radar');
    expect(lastAsked(one({ chat: said('<system-reminder> x y z') }))).toBeUndefined();
    expect(lastAsked(one({}))).toBeUndefined();
  });
});
