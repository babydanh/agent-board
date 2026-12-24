/**
 * NewSession: the dialog that starts a session: a project, the first task, which program and model.
 */

import { type FormEvent, useEffect, useReducer, useState } from 'react';

import type {
  Orchestra,
  OrchestraDefaults,
  OrchestraEngineInfo,
} from '../../../../core/src/orchestra.js';
import { useAccounts } from '../../orchestra/accounts/useAccounts.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { Slot } from '../../orchestra/slots.js';
import { folderName } from '../../orchestra/view.js';
import { Dialog } from './Dialog.js';
import {
  CLAUDE_MODELS,
  createCommand,
  type FormAction,
  formReducer,
  remembered,
  type SessionForm,
  startForm,
  suggestedName,
} from './newSession.js';

interface Props {
  client: OrchestraClient;
  orchestras: readonly Orchestra[];
  /** Project folders to choose from. */
  folders: readonly string[];
  /** The project the user is at. */
  folder: string | null;
  onCreated: (id: string) => void;
  onClose: () => void;
}

/** What the server says a new session may start from. */
function useSetup(client: OrchestraClient, dispatch: (action: FormAction) => void) {
  const [engines, setEngines] = useState<OrchestraEngineInfo[]>([]);
  const [defaults, setDefaults] = useState<OrchestraDefaults>();
  useEffect(() => {
    void client.request('engines.list', {}).then((result) => {
      if (result.ok) setEngines(result.data.engines);
    });
    void client.request('defaults.read', {}).then((result) => {
      if (!result.ok) return;
      setDefaults(result.data);
      dispatch({ type: 'defaults', defaults: result.data });
    });
  }, [client, dispatch]);
  return { engines, defaults };
}

/**
 * Sends the command, then waits for the new session to show up: it gets the first task and is
 * opened. A task that does not go through stays as its draft.
 */
function useCreate(props: Props, form: SessionForm, defaults: OrchestraDefaults | undefined) {
  const { client, orchestras, onCreated } = props;
  const [state, setState] = useState<{ busy: boolean; error: string; known?: Set<string> }>({
    busy: false,
    error: '',
  });
  const made = state.known && orchestras.find((one) => !state.known!.has(one.id))?.id;
  useEffect(() => {
    if (made === undefined) return;
    const task = form.task.trim();
    if (task !== '') {
      client.setDraft(made, undefined, task);
      client.sendDraft(made, undefined);
    }
    if (form.remember && defaults) {
      void client.request('defaults.write', remembered(form, defaults));
    }
    onCreated(made);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once, when the new session shows up
  }, [made]);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (state.busy) return;
    const command = createCommand(form);
    if (typeof command === 'string') return setState({ busy: false, error: command });
    const known = new Set(client.getState().orchestras.map((one) => one.id));
    setState({ busy: true, error: '' });
    const result = await client.send(command);
    setState(result.ok ? { busy: true, error: '', known } : { busy: false, error: result.message });
  };
  return { ...state, submit };
}

interface FieldsProps {
  form: SessionForm;
  engines: readonly OrchestraEngineInfo[];
  dispatch: (action: FormAction) => void;
}

function Program({ form, engines, dispatch }: FieldsProps) {
  const accounts = useAccounts(form.engine)?.accounts ?? [];
  const note = engines.find((one) => one.id === form.engine)?.note;
  return (
    <>
      <div className="cv-fields">
        <label>
          Chạy bằng
          <select
            value={form.engine}
            onChange={(e) => dispatch({ type: 'set', field: 'engine', value: e.target.value })}
          >
            {engines.map((one) => (
              <option key={one.id} value={one.id} disabled={!one.installed}>
                {one.name}
              </option>
            ))}
          </select>
        </label>
        {form.engine === 'claude' && (
          <label>
            Model
            <select
              value={form.model}
              onChange={(e) => dispatch({ type: 'set', field: 'model', value: e.target.value })}
            >
              {CLAUDE_MODELS.map(({ value, label }) => (
                <option key={value} value={value}>
                  {label}
                </option>
              ))}
            </select>
          </label>
        )}
        {accounts.length > 1 && (
          <label>
            Tài khoản
            <select
              value={form.account}
              onChange={(e) => dispatch({ type: 'set', field: 'account', value: e.target.value })}
            >
              <option value="">Đang đăng nhập</option>
              {accounts.map((account) => (
                <option key={account.id} value={account.id}>
                  {account.name}
                </option>
              ))}
            </select>
          </label>
        )}
      </div>
      {note && <small>{note}</small>}
    </>
  );
}

function Body(props: Props) {
  const { client, orchestras, folders, folder, onClose } = props;
  const [form, dispatch] = useReducer(formReducer, null, () =>
    startForm(suggestedName(orchestras), folder ?? ''),
  );
  const { engines, defaults } = useSetup(client, dispatch);
  const create = useCreate(props, form, defaults);
  const set = (field: 'name' | 'folder' | 'task') => (e: { target: { value: string } }) =>
    dispatch({ type: 'set', field, value: e.target.value });
  return (
    <form onSubmit={(event) => void create.submit(event)}>
      {folders.length > 0 && (
        <div className="cv-chips" role="group" aria-label="Dự án">
          {folders.map((path) => (
            <button
              key={path}
              type="button"
              title={path}
              aria-pressed={form.folder === path}
              onClick={() => dispatch({ type: 'set', field: 'folder', value: path })}
            >
              {folderName(path)}
            </button>
          ))}
        </div>
      )}
      <label>
        Thư mục dự án
        <span className="cv-beside">
          <input
            value={form.folder}
            onChange={set('folder')}
            autoComplete="off"
            spellCheck={false}
          />
          <Slot
            name="folder"
            props={{
              engine: form.engine,
              setFolder: (path) => dispatch({ type: 'set', field: 'folder', value: path }),
            }}
          />
        </span>
      </label>
      <label>
        Việc đầu tiên
        <textarea rows={3} value={form.task} onChange={set('task')} placeholder="Có thể để trống" />
      </label>
      <Program form={form} engines={engines} dispatch={dispatch} />
      <label>
        Tên
        <input value={form.name} onChange={set('name')} maxLength={16} autoComplete="off" />
      </label>
      <label className="cv-check">
        <input
          type="checkbox"
          checked={form.remember}
          onChange={(e) => dispatch({ type: 'remember', value: e.target.checked })}
        />
        Nhớ làm mặc định
      </label>
      {create.error && (
        <p className="cv-error" role="alert">
          {create.error}
        </p>
      )}
      <div className="cv-dialog-actions">
        <button type="button" onClick={onClose}>
          Thôi
        </button>
        <button type="submit" className="primary" disabled={create.busy}>
          Tạo
        </button>
      </div>
    </form>
  );
}

export function NewSession(props: Props) {
  return (
    <Dialog client={props.client} title="Phiên mới" onClose={props.onClose}>
      <Body {...props} />
    </Dialog>
  );
}
