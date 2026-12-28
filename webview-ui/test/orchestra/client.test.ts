import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { OrchestraServerMessage } from '../../../core/src/orchestra.js';
import { type Command, draftKey } from '../../src/orchestra/client.js';
import { clientMessages, connect, sample, serverMessages } from './support.js';

const log = (reset: boolean, ...seqs: number[]): OrchestraServerMessage => ({
  type: 'log',
  id: 'o1',
  jobId: 'j1',
  reset,
  lines: seqs.map((seq) => ({ seq, at: seq, kind: 'text', text: `dòng ${seq}` })),
});

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

describe('what the server says', () => {
  it('replays the contract: snapshot, then update, then removed', () => {
    const { client, last } = connect();
    expect(client.getState().connection).toBe('connecting');
    last().open();
    const [snapshot, update, removed] = serverMessages();

    last().receive(snapshot);
    expect(client.getState()).toMatchObject({ connection: 'open', ready: true });
    expect(client.getState().orchestras[0].jobs[1].ask?.detail).toBe('git push origin fix');

    last().receive(update);
    expect(client.getState().orchestras).toHaveLength(1);
    expect(client.getState().orchestras[0].state).toBe('signed_out');

    last().receive(removed);
    expect(client.getState().orchestras).toEqual([]);
  });

  it('leaves the other conductors and the unchanged jobs as the same objects', () => {
    const { client, last } = connect([sample(), { ...sample(), id: 'o2' }]);
    const before = client.getState().orchestras;
    const changed = sample();
    changed.jobs[1].tail = ['mới'];
    last().receive({ type: 'update', orchestra: changed });
    const after = client.getState().orchestras;
    expect(after[1]).toBe(before[1]);
    expect(after[0]).not.toBe(before[0]);
    expect(after[0].jobs[0]).toBe(before[0].jobs[0]);
    expect(after[0].jobs[1].tail).toEqual(['mới']);
    expect(after[0].chat[0]).toBe(before[0].chat[0]);
  });

  it('adds a conductor it has not seen', () => {
    const { client, last } = connect([]);
    last().receive({ type: 'update', orchestra: sample() });
    expect(client.getState().orchestras.map((o) => o.id)).toEqual(['o1']);
  });

  it('ignores a frame that is not JSON', () => {
    const { client, last } = connect([sample()]);
    last().onmessage?.({ data: '{' });
    expect(client.getState().orchestras).toHaveLength(1);
  });
});

describe('commands', () => {
  it('sends every command of the contract as written there, with its own id', () => {
    const { client, last } = connect([sample()]);
    for (const { commandId, ...command } of clientMessages()) {
      expect(commandId).toBeTruthy();
      void client.send(command as Command);
    }
    const strip = (list: object[]) => list.map((m) => ({ ...m, commandId: '' }));
    expect(strip(last().messages())).toEqual(strip(clientMessages()));
    expect(
      new Set(
        last()
          .messages()
          .map((m) => m.commandId),
      ).size,
    ).toBe(clientMessages().length);
  });

  it('resolves on ack and gives the server words on refused', async () => {
    const { client, last } = connect([sample()]);
    const good = client.send({ type: 'stop', id: 'o1' });
    const bad = client.send({ type: 'create', name: 'Cú', folder: 'C:/khong-co' });
    const [first, second] = last().messages();
    last().receive({ type: 'refused', commandId: second.commandId, message: 'Không thấy thư mục' });
    last().receive({ type: 'ack', commandId: first.commandId });
    expect(await good).toEqual({ ok: true });
    expect(await bad).toEqual({ ok: false, message: 'Không thấy thư mục' });
  });

  it('reports a command without ack as not sent and never sends it again', async () => {
    const { client, sockets, last } = connect([sample()]);
    const lost = client.send({ type: 'send', id: 'o1', text: 'sửa giúp' });
    last().drop();
    expect(await lost).toMatchObject({ ok: false });
    vi.advanceTimersByTime(60_000);
    expect(sockets.length).toBeGreaterThan(1);
    last().open();
    last().receive({ type: 'snapshot', orchestras: [sample()] });
    expect(last().sent).toEqual([]);
  });

  it('reports not sent when the server stays silent, or when there is no connection', async () => {
    const { client, last } = connect([sample()]);
    const silent = client.send({ type: 'stop', id: 'o1' });
    vi.advanceTimersByTime(15_000);
    expect(await silent).toMatchObject({ ok: false });
    last().drop();
    expect(await client.send({ type: 'stop', id: 'o1' })).toMatchObject({ ok: false });
  });

  it('refuses a frame over 64 KB before it can cost the socket', async () => {
    const { client, last } = connect([sample()]);
    const result = await client.send({ type: 'send', id: 'o1', text: 'ộ'.repeat(30_000) });
    expect(result).toMatchObject({ ok: false });
    expect(last().sent).toEqual([]);
  });
});

describe('answers', () => {
  it('sends the first of two quick answers only', () => {
    const { client, last } = connect([sample()]);
    client.answer('o1', 'a1', ['allow']);
    client.answer('o1', 'a1', ['deny']);
    expect(last().messages()).toMatchObject([{ type: 'answer', askId: 'a1', values: ['allow'] }]);
    expect(client.getState().answers['o1/a1']).toEqual({ busy: true });
  });

  it('stays closed after the ack and opens again after a refusal', async () => {
    const { client, last } = connect([sample()]);
    client.answer('o1', 'a1', ['allow']);
    const { commandId } = last().messages()[0];
    last().receive({ type: 'refused', commandId, message: 'Đã trả lời rồi' });
    await vi.advanceTimersByTimeAsync(0);
    expect(client.getState().answers['o1/a1']).toEqual({ busy: false, error: 'Đã trả lời rồi' });

    client.answer('o1', 'a1', ['allow']);
    last().receive({ type: 'ack', commandId: last().messages()[1].commandId });
    await vi.advanceTimersByTimeAsync(0);
    expect(client.getState().answers['o1/a1']).toEqual({ busy: true });
  });

  it('forgets an answer once its question is gone', async () => {
    const { client, last } = connect([sample()]);
    client.answer('o1', 'a1', ['allow']);
    last().receive({ type: 'update', orchestra: { ...sample(), jobs: [] } });
    last().receive({ type: 'ack', commandId: last().messages()[0].commandId });
    await vi.advanceTimersByTimeAsync(0);
    expect(client.getState().answers).toEqual({});
  });

  it('can be answered again when a new snapshot still asks', async () => {
    const { client, last } = connect([sample()]);
    client.answer('o1', 'a1', ['allow']);
    last().receive({ type: 'ack', commandId: last().messages()[0].commandId });
    await vi.advanceTimersByTimeAsync(0);
    last().receive({ type: 'snapshot', orchestras: [sample()] });
    expect(client.getState().answers['o1/a1']).toBeUndefined();
  });
});

describe('messages', () => {
  it('keeps one draft per conversation and sends a double press once', async () => {
    const { client, last } = connect([sample()]);
    client.setDraft('o1', undefined, 'thêm nút hoàn tác');
    client.setDraft('o1', 'j1', 'giữ tên cột');
    client.sendDraft('o1', 'j1');
    client.sendDraft('o1', 'j1');
    const sent = last().messages();
    expect(sent).toMatchObject([{ type: 'send', id: 'o1', jobId: 'j1', text: 'giữ tên cột' }]);
    expect(client.getState().drafts['o1/j1']).toMatchObject({ busy: true });
    last().receive({ type: 'ack', commandId: sent[0].commandId });
    await vi.advanceTimersByTimeAsync(0);
    expect(client.getState().drafts['o1/j1']).toBeUndefined();
    expect(client.getState().drafts['o1/']).toMatchObject({ text: 'thêm nút hoàn tác' });
  });

  it('keeps the text and says so when it could not be sent', async () => {
    const { client, last } = connect([sample()]);
    client.setDraft('o1', undefined, 'sửa giúp');
    client.sendDraft('o1', undefined);
    last().drop();
    await vi.advanceTimersByTimeAsync(0);
    const draft = client.getState().drafts['o1/'];
    expect(draft).toMatchObject({ text: 'sửa giúp', busy: false });
    expect(draft.error).toBeTruthy();
  });

  it('TC-REACH-03 keeps what was typed on while the first words were on their way', async () => {
    const { client, last } = connect([sample()]);
    client.setDraft('o1', undefined, 'sửa giúp');
    client.sendDraft('o1', undefined);
    client.setDraft('o1', undefined, 'và nhớ chạy test');
    last().receive({ type: 'ack', commandId: last().messages()[0].commandId });
    await vi.advanceTimersByTimeAsync(0);
    expect(client.getState().drafts['o1/']).toMatchObject({ text: 'và nhớ chạy test' });
    expect(client.getState().drafts['o1/'].busy).toBeFalsy();
    client.sendDraft('o1', undefined);
    expect(last().messages().at(-1)).toMatchObject({ type: 'send', text: 'và nhớ chạy test' });
  });

  it('does not send blanks', () => {
    const { client, last } = connect([sample()]);
    client.setDraft('o1', undefined, '   ');
    client.sendDraft('o1', undefined);
    expect(last().sent).toEqual([]);
  });
});

describe('job logs', () => {
  const of = (client: ReturnType<typeof connect>['client'], jobId: string) =>
    client.getState().logs[draftKey('o1', jobId)]?.lines.map((line) => line.seq);

  it('replaces on reset, appends by seq, skips what it has and logs that are not open', () => {
    const { client, last } = connect([sample()]);
    client.openLog('o1', 'j1');
    last().receive(log(true, 1, 2));
    last().receive(log(false, 2, 3));
    expect(of(client, 'j1')).toEqual([1, 2, 3]);
    last().receive({ ...log(true, 9), jobId: 'j2' } as OrchestraServerMessage);
    expect(of(client, 'j2')).toBeUndefined();
    last().receive(log(true, 7));
    expect(of(client, 'j1')).toEqual([7]);
  });

  it('keeps the newest 500 lines', () => {
    const { client, last } = connect([sample()]);
    client.openLog('o1', 'j1');
    last().receive(log(true, ...Array.from({ length: 500 }, (_, i) => i + 1)));
    last().receive(log(false, 501));
    expect(of(client, 'j1')).toHaveLength(500);
    expect(of(client, 'j1')?.[0]).toBe(2);
  });

  it('follows several logs, leaves the others as they were, and subscribes all again', () => {
    const { client, last } = connect([sample()]);
    client.openLog('o1', 'j1');
    client.openLog('o1', 'j2');
    last().receive(log(true, 1));
    const first = client.getState().logs[draftKey('o1', 'j1')];
    last().receive({ ...log(true, 4), jobId: 'j2' } as OrchestraServerMessage);
    expect(client.getState().logs[draftKey('o1', 'j1')]).toBe(first);
    last().drop();
    vi.advanceTimersByTime(1000);
    last().open();
    expect(last().messages()).toMatchObject([
      { type: 'openLog', jobId: 'j1' },
      { type: 'openLog', jobId: 'j2' },
    ]);
  });

  it('closes a log only when everyone who opened it has closed it', () => {
    const { client, last } = connect([sample()]);
    client.openLog('o1', 'j1');
    client.openLog('o1', 'j1');
    client.closeLog('o1', 'j1');
    expect(of(client, 'j1')).toEqual([]);
    client.closeLog('o1', 'j1');
    client.closeLog('o1', 'j1');
    expect(client.getState().logs).toEqual({});
    expect(last().messages()).toMatchObject([
      { type: 'openLog', jobId: 'j1' },
      { type: 'closeLog', jobId: 'j1' },
    ]);
    expect(last().messages()).toHaveLength(2);
  });
});

describe('connection', () => {
  it('retries by itself, waiting longer each time up to a cap', () => {
    const { client, sockets, last } = connect([sample()]);
    last().drop();
    expect(client.getState()).toMatchObject({ connection: 'lost', ready: true });
    const waits: number[] = [];
    for (let i = 0; i < 7; i++) {
      const count = sockets.length;
      let waited = 0;
      while (sockets.length === count && waited < 60_000) {
        vi.advanceTimersByTime(100);
        waited += 100;
      }
      waits.push(waited);
      last().drop();
    }
    expect(waits[1]).toBeGreaterThan(waits[0]);
    expect(waits[6]).toBe(waits[5]);
    expect(waits[6]).toBeLessThanOrEqual(10_000);
  });

  it.each([
    [4404, 'ended'],
    [4410, 'ended'],
    [4429, 'full'],
  ])('a shared link closed with %i is %s and is not tried again', (code, connection) => {
    const { client, sockets, last } = connect();
    last().open();
    last().drop(code);
    vi.advanceTimersByTime(60_000);
    expect(client.getState().connection).toBe(connection);
    expect(sockets).toHaveLength(1);
  });

  it('starts from the short wait again after a good connection', () => {
    const { sockets, last } = connect([sample()]);
    for (let i = 0; i < 4; i++) {
      last().drop();
      vi.advanceTimersByTime(10_000);
    }
    last().open();
    last().receive({ type: 'snapshot', orchestras: [] });
    last().drop();
    const count = sockets.length;
    vi.advanceTimersByTime(600);
    expect(sockets.length).toBe(count + 1);
  });
});
