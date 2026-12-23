import { createElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';

import { draftKey, type OrchestraClient } from '../../src/orchestra/client.js';
import { FolderButton } from '../../src/orchestra/desktop/CreateForm.js';
import { type SaveState, takeImages } from '../../src/orchestra/desktop/images.js';
import { StartSwitch } from '../../src/orchestra/desktop/StartSwitch.js';
import { FEATURES } from '../../src/orchestra/features.js';
import { connect, sample } from './support.js';

const tick = () => new Promise((resolve) => setTimeout(resolve));
const markup = (element: ReactElement) => renderToStaticMarkup(element);
const nothing = () => {};

const png = (name = 'a.png') => new File(['image'], name, { type: 'image/png' });

/** A message form with a client whose uploads and saves the test answers. */
function box() {
  const { client } = connect([sample()]);
  const id = sample().id;
  let saved = 0;
  vi.spyOn(client, 'upload').mockImplementation(async () => ({ ok: true, data: 'u1' }));
  const request = vi.fn(async () => ({ ok: true, data: { path: `C:/i/${(saved += 1)}.png` } }));
  client.request = request as unknown as OrchestraClient['request'];
  const form = new EventTarget();
  const states: SaveState[] = [];
  const stop = takeImages(
    form as HTMLFormElement,
    client,
    () => ({ id }),
    (state) => states.push(state),
  );
  /** Fires an event; returns whether the browser still acts on it. */
  const fire = (type: string, data: object = {}) =>
    form.dispatchEvent(Object.assign(new Event(type, { cancelable: true }), data));
  const paste = (files: File[], text = '') =>
    fire('paste', { clipboardData: { files, getData: () => text } });
  const drop = (files: File[]) => fire('drop', { dataTransfer: { files, types: ['Files'] } });
  const draft = () => client.getState().drafts[draftKey(id)]?.text ?? '';
  return { client, id, request, states, stop, fire, paste, drop, draft };
}

describe('images in the message box', () => {
  it('are kept by the server, and their paths join the text', async () => {
    const { client, id, paste, drop, draft, request, states } = box();
    client.setDraft(id, undefined, 'Xem');
    expect(paste([png(), png()])).toBe(false);
    expect(states.at(-1)).toEqual({ saving: true, error: '' });
    await tick();
    expect(request).toHaveBeenCalledWith('desktop.saveImage', { upload: 'u1', mime: 'image/png' });
    expect(draft()).toBe('Xem C:/i/1.png C:/i/2.png ');
    expect(states.at(-1)).toEqual({ saving: false, error: '' });
    expect(drop([png()])).toBe(false);
    await tick();
    expect(draft()).toBe('Xem C:/i/1.png C:/i/2.png C:/i/3.png ');
  });

  it('hold the message back until they are kept', async () => {
    const { paste, fire } = box();
    expect(fire('submit')).toBe(true);
    paste([png()]);
    expect(fire('submit')).toBe(false);
    await tick();
    expect(fire('submit')).toBe(true);
  });

  it('leave text alone, also when a picture of it comes along', () => {
    const { paste, states } = box();
    expect(paste([], 'chữ')).toBe(true);
    expect(paste([png()], 'a table')).toBe(true);
    expect(states).toEqual([]);
  });

  it('say why something else was not taken', async () => {
    const { drop, draft, request, states } = box();
    expect(drop([new File(['x'], 'a.pdf', { type: 'application/pdf' })])).toBe(false);
    await tick();
    expect(states.at(-1)?.error).toContain('Chỉ gửi được ảnh');
    expect(request).not.toHaveBeenCalled();
    expect(draft()).toBe('');
  });

  it('do not disturb a message on its way', async () => {
    const { client, id, paste, request } = box();
    client.setDraft(id, undefined, 'đi');
    client.sendDraft(id, undefined);
    paste([png()]);
    await tick();
    expect(request).not.toHaveBeenCalled();
    expect(client.getState().drafts[draftKey(id)]).toMatchObject({ text: 'đi', busy: true });
  });
});

describe('the parts of the desktop', () => {
  it('take their places', () => {
    expect(Object.keys(FEATURES.desktop).sort()).toEqual(['allView', 'createForm', 'messageBox']);
  });

  it('offer the folder dialog as a button that sends nothing', () => {
    const button = markup(createElement(FolderButton, { busy: false, error: '', onPick: nothing }));
    expect(button).toContain('type="button"');
    expect(button).toContain('Chọn thư mục');
    const open = markup(createElement(FolderButton, { busy: true, error: '', onPick: nothing }));
    expect(open).toContain('disabled');
  });

  it('show the start with Windows as it is', () => {
    const shown = (on: boolean) =>
      markup(createElement(StartSwitch, { on, busy: false, error: '', onTurn: nothing }));
    expect(shown(false)).toContain('Mở cùng Windows');
    expect(shown(false)).not.toContain('checked');
    expect(shown(true)).toContain('checked');
  });
});
