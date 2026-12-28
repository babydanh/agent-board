import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';

import type { OrchestraClient } from '../../src/orchestra/client.js';
import { FEATURES } from '../../src/orchestra/features.js';
import { ClientContext } from '../../src/orchestra/hooks.js';
import { findOrStart, findScreen, typist } from '../../src/orchestra/terminal/session.js';
import TerminalTab from '../../src/orchestra/terminal/TerminalTab.js';
import { connect, sample } from './support.js';

const tick = () => new Promise((resolve) => setImmediate(resolve));

function fake(terminals: object[]) {
  const request = vi.fn(async (type: string) =>
    type === 'terminal.list'
      ? { ok: true, data: { terminals } }
      : { ok: true, data: { terminalId: 't9', title: 'PowerShell' } },
  );
  return { client: { request } as unknown as OrchestraClient, request };
}
const size = { cols: 90, rows: 20 };

describe('the terminal of a conductor', () => {
  it('goes on with the shell that runs', async () => {
    const running = { terminalId: 't1', title: 'PowerShell' };
    const { client, request } = fake([running]);
    const found = await findOrStart(client, 'o1', size, () => false);
    expect(found).toEqual({ ok: true, data: running });
    expect(request).toHaveBeenCalledTimes(1);
  });

  it('starts one in the size of the page when none runs', async () => {
    const { client, request } = fake([]);
    const found = await findOrStart(client, 'o1', size, () => false);
    expect(found).toMatchObject({ ok: true, data: { terminalId: 't9' } });
    expect(request).toHaveBeenLastCalledWith('terminal.start', { id: 'o1', ...size });
  });

  it('looks for and starts the one of a job when it is given', async () => {
    const { client, request } = fake([]);
    await findOrStart(client, 'o1', size, () => false, 'j2');
    expect(request.mock.calls).toEqual([
      ['terminal.list', { id: 'o1', jobId: 'j2' }],
      ['terminal.start', { id: 'o1', jobId: 'j2', ...size }],
    ]);
  });

  it('starts nothing for a tab that was left meanwhile', async () => {
    const { client, request } = fake([]);
    await findOrStart(client, 'o1', size, () => true);
    expect(request).toHaveBeenCalledTimes(1);
  });

  it('TC-SCREEN-02 finds the Claude Code of a conductor and never starts a shell in its place', async () => {
    const running = { terminalId: 't4', title: 'Claude Code' };
    const there = fake([running]);
    expect(await findScreen(there.client, 'o1')).toEqual({ ok: true, data: running });
    const { client, request } = fake([]);
    expect(await findScreen(client, 'o1')).toMatchObject({ ok: false });
    expect(request.mock.calls).toEqual([['terminal.list', { id: 'o1', screen: true }]]);
  });

  it('is a tab that offers to close the shell', () => {
    expect(FEATURES.terminal.conductorTab?.label).toBe('Terminal');
    const { client } = connect([sample()]);
    const tab = createElement(TerminalTab, { orchestra: sample() });
    const markup = renderToStaticMarkup(createElement(ClientContext, { value: client }, tab));
    expect(markup).toContain('aria-label="Đóng terminal"');
    // Tab belongs to the shell: the way out by keyboard is told.
    expect(markup).toContain('F6 để rời');
  });
});

describe('typing', () => {
  it('sends one request at a time and joins what is typed meanwhile', async () => {
    const answers: ((result: { ok: boolean }) => void)[] = [];
    const send = vi.fn((data: string) => {
      void data;
      return new Promise<{ ok: boolean }>((resolve) => answers.push(resolve));
    });
    const type = typist(send);
    type('a');
    type('b');
    type('c');
    expect(send.mock.calls).toEqual([['a']]);
    answers[0]({ ok: true });
    await tick();
    expect(send.mock.calls).toEqual([['a'], ['bc']]);
    answers[1]({ ok: true });
    await tick();
    type('d');
    expect(send).toHaveBeenLastCalledWith('d');
  });

  it('cuts a long paste without breaking a character', async () => {
    const sent: string[] = [];
    const type = typist(async (data) => {
      sent.push(data);
      return { ok: true };
    });
    const text = 'x' + '😀'.repeat(10_000);
    type(text);
    await tick();
    expect(sent.length).toBeGreaterThan(1);
    expect(sent.join('')).toBe(text);
    // Throws on half a character.
    expect(() => sent.map(encodeURIComponent)).not.toThrow();
  });

  it('never types later what could not be sent', async () => {
    const send = vi.fn(async () => ({ ok: false }));
    const type = typist(send);
    type('rm ');
    type('-rf');
    await tick();
    expect(send).toHaveBeenCalledTimes(1);
    type('ls');
    expect(send).toHaveBeenLastCalledWith('ls');
  });
});
