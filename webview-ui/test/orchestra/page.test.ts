import { createElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra, OrchestraAsk } from '../../../core/src/orchestra.js';
import { App } from '../../src/orchestra/App.js';
import { Ask } from '../../src/orchestra/Ask.js';
import type { OrchestraClient } from '../../src/orchestra/client.js';
import { ClientContext } from '../../src/orchestra/hooks.js';
import { Kanban } from '../../src/orchestra/Kanban.js';
import { Panel } from '../../src/orchestra/Panel.js';
import { connect, job, sample } from './support.js';

const html = (client: OrchestraClient, element: ReactElement) =>
  renderToStaticMarkup(createElement(ClientContext, { value: client }, element));
const page = (client: OrchestraClient) => html(client, createElement(App));
const nothing = () => {};

const question: OrchestraAsk = {
  id: 'q1',
  kind: 'question',
  text: 'Chạy phần nào?',
  options: [
    { value: 'a', label: 'Bộ lọc' },
    { value: 'b', label: 'Xuất file', hint: 'chậm hơn' },
  ],
  multi: false,
};
const askHtml = (client: OrchestraClient, ask: OrchestraAsk) =>
  html(client, createElement(Ask, { orchestraId: 'o1', ask }));

describe('questions', () => {
  it('shows what a permission would run, and no free answer', () => {
    const { client } = connect([sample()]);
    const markup = askHtml(client, sample().jobs[1].ask!);
    expect(markup).toMatch(/<pre[^>]*>git push origin fix<\/pre>/);
    expect(markup).toContain('Cho phép');
    expect(markup).not.toContain('Khác');
  });

  it('gives one button per option, plus an answer in own words', () => {
    const markup = askHtml(connect([sample()]).client, question);
    expect(markup.match(/<button/g)).toHaveLength(3);
    expect(markup).toContain('Khác');
    expect(markup).not.toContain('checkbox');
  });

  it('uses checkboxes and one send button when several may be chosen', () => {
    const markup = askHtml(connect([sample()]).client, { ...question, multi: true });
    expect(markup.match(/type="checkbox"/g)).toHaveLength(2);
    expect(markup.match(/type="submit"/g)).toHaveLength(1);
  });

  it('closes every button after the first press', () => {
    const { client } = connect([sample()]);
    client.answer('o1', 'a1', ['allow']);
    const buttons = askHtml(client, sample().jobs[1].ask!).match(/<button[^>]*>/g)!;
    expect(buttons).toHaveLength(2);
    expect(buttons.every((b) => b.includes('disabled'))).toBe(true);
  });

  it('shows a conductor question on its canvas, in its chat and in Kanban', () => {
    const o = { ...sample(), jobs: [], ask: question };
    const { client } = connect([o]);
    const kanban = createElement(Kanban, { orchestras: [o], all: false, onOpen: nothing });
    const chat = createElement(Panel, { orchestra: o, onOpen: nothing, onClose: nothing });
    for (const markup of [page(client), html(client, kanban), html(client, chat)]) {
      expect(markup).toContain('Chạy phần nào?');
      expect(markup).toContain('Xuất file');
    }
  });
});

describe('page states', () => {
  it('waits for the first snapshot before saying there is nobody', () => {
    const { client, last } = connect();
    expect(page(client)).toContain('Đang kết nối');
    last().open();
    last().receive({ type: 'snapshot', orchestras: [] });
    const markup = page(client);
    expect(markup).toContain('nhạc trưởng đầu tiên');
    expect(markup).toContain('name="folder"');
  });

  it('keeps showing the work when the connection is lost', () => {
    const { client, last } = connect([sample()]);
    last().drop();
    const markup = page(client);
    expect(markup).toContain('Mất kết nối');
    expect(markup).toContain('Sửa lưu đội hình');
  });

  it('says over the work that the link ended, readable on top of it', () => {
    const { client, last } = connect([sample()]);
    last().drop(4410);
    const markup = page(client);
    expect(markup).toContain('<p class="net" role="status">Link đã tắt');
    expect(markup).toContain('Sửa lưu đội hình');
  });

  it.each([
    [4404, 'Link đã tắt'],
    [4410, 'Link đã tắt'],
    [4429, 'Link đã đủ người xem'],
  ])('says why a shared link closed with %i, and offers nothing', (code, words) => {
    const { client, last } = connect();
    last().open();
    last().drop(code);
    const markup = page(client);
    expect(markup).toContain(words);
    expect(markup).not.toContain('nối');
    expect(markup).not.toContain('<button');
  });

  it('tells a signed-out user what to do', () => {
    const { client } = connect([{ ...sample(), state: 'signed_out', jobs: [] }]);
    expect(page(client)).toContain('/login');
  });

  it('offers to stop only while something runs', () => {
    const stop = 'aria-label="Dừng Cáo"';
    expect(page(connect([sample()]).client)).toContain(stop);
    expect(page(connect([{ ...sample(), state: 'idle', jobs: [] }]).client)).not.toContain(stop);
  });
});

describe('text from outside', () => {
  const evil = '<img src=x onerror=alert(1)>';

  it('never becomes HTML', () => {
    const o: Orchestra = {
      ...sample(),
      name: evil,
      jobs: [job('j1', [], { title: evil, tail: [evil] })],
      chat: [
        { id: 'c1', at: 1, kind: 'text', text: evil },
        { id: 'c2', at: 2, kind: 'job', jobId: 'j1' },
        { id: 'c3', at: 3, kind: 'job', jobId: 'gone' },
      ],
    };
    const { client, last } = connect([o]);
    client.openLog('o1', 'j1');
    last().receive({
      type: 'log',
      id: 'o1',
      jobId: 'j1',
      reset: true,
      lines: [{ seq: 1, at: 1, kind: 'tool', text: `${evil} +14 −3` }],
    });
    const chat = createElement(Panel, { orchestra: o, onOpen: nothing, onClose: nothing });
    const log = createElement(Panel, {
      orchestra: o,
      job: o.jobs[0],
      onOpen: nothing,
      onClose: nothing,
    });
    for (const markup of [page(client), html(client, chat), html(client, log)]) {
      expect(markup).toContain('&lt;img');
      expect(markup).not.toContain('<img');
    }
    expect(html(client, log)).toContain('<span class="add">+14</span>');
  });
});

describe('kanban', () => {
  it('says in words that a job failed or was stopped', () => {
    const jobs = [job('a', [], { state: 'failed' }), job('b', [], { state: 'stopped' })];
    const o = { ...sample(), jobs };
    const board = createElement(Kanban, { orchestras: [o], all: true, onOpen: nothing });
    const markup = html(connect([o]).client, board);
    expect(markup).toContain('Lỗi');
    expect(markup).toContain('Đã dừng');
  });
});

describe('a fresh session', () => {
  const panel = (state: 'idle' | 'running') => {
    const o = { ...sample(), state, ask: undefined, jobs: [] };
    const chat = createElement(Panel, { orchestra: o, onOpen: nothing, onClose: nothing });
    return html(connect([o]).client, chat);
  };

  it('is offered for a conductor at rest, and not while it works', () => {
    expect(panel('idle')).toContain('aria-label="Phiên mới cho');
    expect(panel('running')).not.toContain('aria-label="Phiên mới cho');
  });
});
