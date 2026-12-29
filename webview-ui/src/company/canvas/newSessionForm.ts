/** newSession: what the form of a new session holds and the command it makes. Pure. */

import type { OrchestraDefaults, OrchestraEngine } from '../../../../core/src/orchestra.js';
import type { Command } from '../../orchestra/client.js';

const NAMES = ['Cáo', 'Rái cá', 'Sơn ca', 'Nhím', 'Gấu', 'Sóc', 'Mèo rừng', 'Hạc'];

/** Models Claude Code takes by these short names; the empty one is its own choice. */
export const CLAUDE_MODELS = [
  { value: 'opus', label: 'Opus' },
  { value: 'sonnet', label: 'Sonnet' },
  { value: 'haiku', label: 'Haiku' },
  { value: '', label: 'Mặc định' },
] as const;

export interface SessionForm {
  name: string;
  folder: string;
  task: string;
  engine: OrchestraEngine;
  model: string;
  account: string;
  /** Where its children run; '' leaves it to the app. */
  mode: string;
  remember: boolean;
  /** The user chose the program or model: defaults that arrive later leave them. */
  chosen: boolean;
}

export type FormAction =
  | {
      type: 'set';
      field: 'name' | 'folder' | 'task' | 'model' | 'account' | 'mode';
      value: string;
    }
  | { type: 'set'; field: 'engine'; value: string }
  | { type: 'remember'; value: boolean }
  | { type: 'defaults'; defaults: OrchestraDefaults };

export const suggestedName = (taken: readonly { name: string }[]): string =>
  NAMES.find((name) => taken.every((other) => other.name !== name)) ?? NAMES[0];

export const startForm = (name: string, folder: string): SessionForm => ({
  name,
  folder,
  task: '',
  engine: 'claude',
  model: '',
  account: '',
  mode: '',
  remember: false,
  chosen: false,
});

export function formReducer(form: SessionForm, action: FormAction): SessionForm {
  if (action.type === 'remember') return { ...form, remember: action.value };
  if (action.type === 'defaults') {
    if (form.chosen) return form;
    const { engine = 'claude', model = '', account = '', mode = '' } = action.defaults;
    return { ...form, engine, model, account, mode };
  }
  if (action.field === 'engine') {
    const engine = action.value === 'omp' ? 'omp' : 'claude';
    if (engine === form.engine) return { ...form, chosen: true };
    return { ...form, engine, model: '', account: '', chosen: true };
  }
  const chosen = form.chosen || ['model', 'account', 'mode'].includes(action.field);
  return { ...form, [action.field]: action.value, chosen };
}

/** The command, or what is missing, for the user. */
export function createCommand(form: SessionForm, suggested = ''): Command | string {
  const name = form.name.trim() || suggested;
  const folder = form.folder.trim();
  if (name === '') return 'Đặt tên cho phiên.';
  if (folder === '') return 'Chọn thư mục dự án.';
  const { engine, model, account, mode } = form;
  return {
    type: 'create',
    name,
    folder,
    engine,
    // Sent even when empty: "none" is a choice, not "whatever is remembered".
    model,
    account,
    mode,
  };
}

export function remembered(form: SessionForm, before: OrchestraDefaults): OrchestraDefaults {
  const { engine, model, account, mode } = form;
  return {
    askPlan: before.askPlan,
    fullRights: before.fullRights,
    keepAwake: before.keepAwake,
    engine,
    ...(model === '' ? {} : { model }),
    ...(account === '' ? {} : { account }),
    ...(mode === '' ? {} : { mode }),
  };
}
