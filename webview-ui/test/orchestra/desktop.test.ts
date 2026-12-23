import { createElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';

import { draftKey, type OrchestraClient } from '../../src/orchestra/client.js';
import { FolderButton } from '../../src/orchestra/desktop/CreateForm.js';
import { savesOf, type SaveState, takeImages } from '../../src/orchestra/desktop/images.js';
import { StartSwitch } from '../../src/orchestra/desktop/StartSwitch.js';
import { FEATURES } from '../../src/orchestra/features.js';
import { connect, sample } from './support.js';

const tick = () => new Promise((resolve) => setTimeout(resolve));
const markup = (element: ReactElement) => renderToStaticMarkup(element);
const nothing = () => {};

const png = (name = 'a.png') => new File(['image'], name, { type: 'image/png' });

/** A form that writes to `id`. */
function formOf(client: OrchestraClient, id: string) {
  const form = new EventTarget();
  const stop = takeImages(form as HTMLFormElement, savesOf(client), { id });
  /** Fires an event; returns whether the browser still acts on it. */
  const fire = (type: string, data: object = {}) =>
    form.dispatchEvent(Object.assign(new Event(type, { cancelable: true }), data));
  const paste = (files: File[], text = '') =>
    fire('paste', { clipboardData: { files, getData: () => text } });
  const drop = (files: File[]) => fire('drop', { dataTransfer: { files, types: ['Files'] } });
  const draft = () => client.getState().drafts[draftKey(id)]?.text ?? '';
  return { stop, fire, paste, drop, draft };
}

/** A message form with a client whose uploads and saves the test answers. */
function box() {
  const { client } = connect([sample()]);
  const id = sample().id;
  let saved = 0;
  vi.spyOn(client, 'upload').mockImplementation(async () => ({ ok: true, data: 'u1' }));
  const request = vi.fn(async () => ({ ok: true, data: { path: `C:/i/${(saved += 1)}.png` } }));
  client.request = request as unknown as OrchestraClient['request'];
  const saves = savesOf(client);
  const states: SaveState[] = [];
  saves.subscribe(() => states.push(saves.state(draftKey(id))));
  return { client, id, request, saves, states, ...formOf(client, id) };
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
    const { client, id, paste, request, states } = box();
    client.setDraft(id, undefined, 'đi');
    client.sendDraft(id, undefined);
    paste([png()]);
    await tick();
    expect(request).not.toHaveBeenCalled();
    expect(client.getState().drafts[draftKey(id)]).toMatchObject({ text: 'đi', busy: true });
    expect(states.at(-1)?.error).toContain('Đang gửi');
  });

  it('hold the message back in every form that writes to the same one', async () => {
    const { client, id, paste, stop } = box();
    paste([png()]);
    stop();
    const again = formOf(client, id);
    expect(again.fire('submit')).toBe(false);
    expect(formOf(client, 'other').fire('submit')).toBe(true);
    await tick();
    expect(again.fire('submit')).toBe(true);
    expect(again.draft()).toBe('C:/i/1.png ');
  });

  it('wait their turn when more come, each for the one it was meant for', async () => {
    const { client, paste, draft } = box();
    const other = formOf(client, 'other');
    paste([png()]);
    other.paste([png()]);
    paste([png()]);
    await tick();
    expect(draft()).toBe('C:/i/1.png C:/i/3.png ');
    expect(other.draft()).toBe('C:/i/2.png ');
  });

  it('are not left waiting behind an open folder dialog', async () => {
    const { paste, fire, saves, request, states } = box();
    saves.picking = true;
    paste([png()]);
    await tick();
    expect(request).not.toHaveBeenCalled();
    expect(states.at(-1)?.error).toContain('hộp chọn thư mục');
    expect(fire('submit')).toBe(true);
  });

  it('let the message go when one cannot be read', async () => {
    const { paste, fire, states } = box();
    const broken = png();
    broken.arrayBuffer = () => Promise.reject(new Error('gone'));
    paste([broken]);
    await tick();
    expect(states.at(-1)).toEqual({ saving: false, error: 'Không lưu được ảnh.' });
    expect(fire('submit')).toBe(true);
  });

  it('keep what went wrong with the one it was for', async () => {
    const { drop, saves, id } = box();
    drop([new File(['x'], 'a.pdf', { type: 'application/pdf' })]);
    await tick();
    expect(saves.state(draftKey(id)).error).not.toBe('');
    expect(saves.state(draftKey('other'))).toEqual({ saving: false, error: '' });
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
