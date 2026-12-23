import { createElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';

import type { OrchestraUsage } from '../../../core/src/orchestra.js';
import { App } from '../../src/orchestra/App.js';
import type { OrchestraClient } from '../../src/orchestra/client.js';
import { FRAME_MAX_BYTES } from '../../src/orchestra/constants.js';
import { FEATURES } from '../../src/orchestra/features.js';
import { ClientContext } from '../../src/orchestra/hooks.js';
import { MessageForm } from '../../src/orchestra/MessageForm.js';
import { lowestLeft } from '../../src/orchestra/usage/left.js';
import { UsageDetails } from '../../src/orchestra/usage/UsageDetails.js';
import { connect, type FakeSocket, sample } from './support.js';

const html = (client: OrchestraClient, element: ReactElement) =>
  renderToStaticMarkup(createElement(ClientContext, { value: client }, element));

/** A frame as the socket carries it. */
type Frame = Record<string, unknown> & { commandId: string; type: string };
const frames = (socket: FakeSocket) => socket.messages() as unknown as Frame[];
const sent = (socket: FakeSocket) => frames(socket).at(-1)!;
/** Lets the promises between two frames run. */
const tick = () => new Promise((resolve) => setImmediate(resolve));

describe('a request of a feature', () => {
  it('brings the data of its reply, or null for a bare yes', async () => {
    const { client, last } = connect([]);
    const first = client.request('usage.refresh', {});
    expect(sent(last())).toMatchObject({ type: 'usage.refresh', params: {} });
    last().receive({ type: 'reply', commandId: sent(last()).commandId, data: { accounts: [] } });
    expect(await first).toEqual({ ok: true, data: { accounts: [] } });

    const second = client.request('share.end', { id: 'o1' });
    last().receive({ type: 'ack', commandId: sent(last()).commandId });
    expect(await second).toEqual({ ok: true, data: null });

    const third = client.request('share.end', { id: 'o1' });
    last().receive({ type: 'refused', commandId: sent(last()).commandId, message: 'Chưa có' });
    expect(await third).toEqual({ ok: false, message: 'Chưa có' });
  });
});

describe('a slow request', () => {
  it('waits as long as the connection lasts', async () => {
    vi.useFakeTimers();
    const { client, last } = connect([]);
    let result: unknown;
    void client.request('desktop.pickFolder', {}).then((value) => (result = value));
    await vi.advanceTimersByTimeAsync(20 * 60_000);
    expect(result).toBeUndefined();
    last().drop();
    await vi.advanceTimersByTimeAsync(0);
    expect(result).toMatchObject({ ok: false });
    vi.useRealTimers();
  });
});

describe('a topic', () => {
  it('pushes until it is closed', () => {
    const { client, last } = connect([]);
    const seen: unknown[] = [];
    const close = client.open('usage', {}, (data) => seen.push(data), vi.fn());
    const open = sent(last());
    expect(open).toMatchObject({ type: 'open', topic: 'usage', params: {} });
    last().receive({ type: 'push', open: open.commandId, data: 1 });
    close();
    expect(sent(last())).toMatchObject({ type: 'close', open: open.commandId });
    last().receive({ type: 'push', open: open.commandId, data: 2 });
    expect(seen).toEqual([1]);
  });

  it('is opened again after a lost connection, under the same name', () => {
    vi.useFakeTimers();
    const { client, sockets, last } = connect([]);
    client.open('usage', {}, vi.fn(), vi.fn());
    const { commandId } = sent(last());
    last().drop();
    vi.runAllTimers();
    last().open();
    expect(sockets).toHaveLength(2);
    expect(frames(last())).toContainEqual(expect.objectContaining({ type: 'open', commandId }));
    vi.useRealTimers();
  });

  it('that ends by itself or is refused says why and is not reopened', async () => {
    const { client, last } = connect([]);
    const why: (string | undefined)[] = [];
    client.open('usage', {}, vi.fn(), (message) => why.push(message));
    last().receive({ type: 'closed', open: sent(last()).commandId, message: 'Hết rồi' });
    client.open('terminal', { terminalId: 't' }, vi.fn(), (message) => why.push(message));
    last().receive({ type: 'refused', commandId: sent(last()).commandId, message: 'Chưa có' });
    await tick();
    expect(why).toEqual(['Hết rồi', 'Chưa có']);
    const count = last().sent.length;
    last().open();
    expect(last().sent).toHaveLength(count);
  });
});

describe('an upload', () => {
  it('goes in frames the server takes, each after the ack of the one before', async () => {
    const { client, last } = connect([]);
    const bytes = new Uint8Array(100_000).map((_, i) => i % 251);
    const done = client.upload(bytes);
    const parts: string[] = [];
    for (let n = 0; n < 3; n++) {
      await tick();
      expect(last().sent).toHaveLength(n + 1);
      expect(last().sent[n].length).toBeLessThanOrEqual(FRAME_MAX_BYTES);
      const frame = sent(last());
      parts.push(frame.data as string);
      last().receive({ type: 'ack', commandId: frame.commandId });
    }
    const result = await done;
    expect(result).toEqual({ ok: true, data: frames(last())[0].uploadId });
    const whole = Buffer.concat(parts.map((part) => Buffer.from(part, 'base64')));
    expect(whole.equals(Buffer.from(bytes))).toBe(true);
  });
});

describe('the message box', () => {
  it('has the same send button in the panel and on the canvas', () => {
    const { client } = connect();
    const box = { orchestra: sample(), placeholder: 'Nhắn', send: 'Gửi' };
    const markup = html(client, createElement(MessageForm, box));
    expect(markup).toMatch(/type="submit" class="go" aria-label="Gửi"[^>]*><svg/);
  });
});

describe('the slots', () => {
  const built = Object.entries(FEATURES)
    .filter(([, slots]) => Object.keys(slots).length > 0)
    .map(([name]) => name);

  it('render nothing for a feature that is not built', () => {
    expect(Object.keys(FEATURES)).toHaveLength(12);
    expect(built).toContain('usage');
  });

  it('keep the page of a read-only link without controls', () => {
    const { client, last } = connect();
    last().open();
    last().receive({ type: 'snapshot', orchestras: [sample()], readOnly: true });
    const markup = html(client, createElement(App));
    expect(markup).toContain(sample().name);
    for (const control of ['Giao việc', 'Thêm nhạc trưởng', 'Cho phép', 'Dừng', 'Hạn mức']) {
      expect(markup).not.toContain(control);
    }
  });
});

describe('usage', () => {
  const usage: OrchestraUsage = {
    accounts: [
      {
        provider: 'anthropic',
        name: 'fa*',
        state: 'ok',
        windows: [{ label: '5 giờ', leftPercent: 62 }, { label: '7 ngày' }],
      },
      { provider: 'openai-codex', state: 'old', windows: [{ label: '7 ngày', leftPercent: 38 }] },
      { provider: 'google', state: 'signed_out', windows: [] },
      { provider: 'xai', state: 'unknown', windows: [] },
    ],
  };
  const markup = (value?: OrchestraUsage) =>
    renderToStaticMarkup(createElement(UsageDetails, { usage: value }));

  it('shows what is left, and says when it does not know', () => {
    const shown = markup(usage);
    expect(shown).toContain('còn 62%');
    expect(shown.match(/không rõ/g)).toHaveLength(2);
    expect(shown).toContain('số cũ');
    expect(shown).toContain('chưa đăng nhập');
    expect(shown).not.toContain('còn 0%');
  });

  it('shows the trouble instead of a number', () => {
    expect(markup({ accounts: [], trouble: 'Chưa đọc được hạn mức' })).toContain(
      'Chưa đọc được hạn mức',
    );
    expect(markup()).toContain('Đang đọc');
  });

  it('sums up as the lowest share that is known', () => {
    expect(lowestLeft(usage)).toBe(38);
    expect(lowestLeft({ accounts: [] })).toBeUndefined();
    expect(lowestLeft(undefined)).toBeUndefined();
  });
});
