import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { NewSession } from '../src/company/canvas/NewSession.js';
import {
  createCommand,
  formReducer,
  remembered,
  startForm,
  suggestedName,
} from '../src/company/canvas/newSessionForm.js';
import { OrchestraClient } from '../src/orchestra/client.js';

const set = (field: 'name' | 'folder' | 'task' | 'engine' | 'model', value: string) =>
  ({ type: 'set', field, value }) as const;
const defaults = {
  type: 'defaults',
  defaults: { engine: 'omp', model: 'gpt', askPlan: true, keepAwake: true },
} as const;

describe('the form of a new session', () => {
  const start = startForm('Cáo', 'C:/work/shop');

  it('suggests a name nobody has', () => {
    expect(suggestedName([])).toBe('Cáo');
    expect(suggestedName([{ name: 'Cáo' }])).toBe('Rái cá');
    const all = Array.from({ length: 8 }, (_, i) => suggestedName([]) + i);
    expect(suggestedName(all.map((name) => ({ name })))).toBe('Cáo');
  });

  it('takes the remembered defaults, without overruling what was chosen meanwhile', () => {
    expect(formReducer(start, defaults)).toMatchObject({ engine: 'omp', model: 'gpt' });
    const chosen = formReducer(start, set('engine', 'claude'));
    expect(formReducer(chosen, defaults)).toMatchObject({ engine: 'claude', model: '' });
  });

  it('forgets the model and account of the other program', () => {
    const form = formReducer(formReducer(start, set('model', 'opus')), set('engine', 'omp'));
    expect(form.model).toBe('');
  });

  it('takes the suggested name when none is typed, and says where the children run', () => {
    expect(createCommand({ ...start, name: ' ', mode: 'cloud' }, 'Sơn ca')).toMatchObject({
      name: 'Sơn ca',
      mode: 'cloud',
    });
    expect(
      remembered({ ...start, mode: 'home' }, { askPlan: true, keepAwake: true }),
    ).toMatchObject({ mode: 'home' });
  });

  it('makes the command, or says what is missing', () => {
    expect(createCommand({ ...start, name: ' ' })).toBe('Đặt tên cho phiên.');
    expect(createCommand({ ...start, folder: '' })).toBe('Chọn thư mục dự án.');
    expect(createCommand({ ...start, model: 'opus' })).toEqual({
      type: 'create',
      name: 'Cáo',
      folder: 'C:/work/shop',
      engine: 'claude',
      model: 'opus',
      // "None" is sent: otherwise the server fills in what is remembered.
      account: '',
      mode: '',
    });
  });

  it('remembers the program and model and leaves the switches as they are', () => {
    const before = { model: 'opus', askPlan: false, keepAwake: true };
    expect(remembered({ ...start, engine: 'claude' }, before)).toEqual({
      engine: 'claude',
      askPlan: false,
      keepAwake: true,
    });
  });
});

const markup = (folder: string | null) =>
  renderToStaticMarkup(
    createElement(NewSession, {
      client: new OrchestraClient(() => {
        throw new Error('no socket');
      }),
      orchestras: [],
      folders: ['/work/shop', '/work/site'],
      folder,
      onCreated: () => {},
      onClose: () => {},
    }),
  );
const pressed = (html: string) =>
  [...html.matchAll(/title="([^"]*)" aria-pressed="true"/g)].map((match) => match[1]);

describe('the folder of a new session', () => {
  it('is the Project in view, else the first one', () => {
    expect(pressed(markup('/work/site'))).toEqual(['/work/site']);
    expect(pressed(markup(null))).toEqual(['/work/shop']);
  });
});
