/**
 * NewSession: the dialog that starts a session: a project, the first task, which program and model.
 */

import { type CSSProperties, type FormEvent, useEffect, useReducer, useState } from 'react';

import type {
  Orchestra,
  OrchestraDefaults,
  OrchestraEngineInfo,
} from '../../../../core/src/orchestra.js';
import { useAccounts } from '../../orchestra/accounts/useAccounts.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { ClientContext, useTopic } from '../../orchestra/hooks.js';
import { Slot } from '../../orchestra/slots.js';
import { folderName } from '../../orchestra/view.js';
import { Icon } from '../components/Icon.js';
import { sessionFaceHue } from '../projects/projectTreeView.js';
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
} from './newSessionForm.js';
import { Seg } from './Seg.js';
import { whereOptions } from './where.js';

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
    const command = createCommand(form, suggestedName(orchestras));
    if (typeof command === 'string') return setState({ busy: false, error: command });
    const known = new Set(client.getState().orchestras.map((one) => one.id));
    setState({ busy: true, error: '' });
    const result = await client.send(command);
    setState(result.ok ? { busy: true, error: '', known } : { busy: false, error: result.message });
  };
  return { ...state, submit };
}

interface FieldsProps {
  client: OrchestraClient;
  form: SessionForm;
  engines: readonly OrchestraEngineInfo[];
  dispatch: (action: FormAction) => void;
}

const ENGINES = [
  { value: 'claude', label: 'Claude Code' },
  { value: 'omp', label: 'omp' },
];

/** The program, its model and account, and where its children run. */
function Program({ client, form, engines, dispatch }: FieldsProps) {
  const accounts = useAccounts(form.engine)?.accounts ?? [];
  const { data } = useTopic('route', {});
  const note = engines.find((one) => one.id === form.engine)?.note;
  const set = (field: 'engine' | 'model' | 'account' | 'mode') => (value: string) =>
    dispatch({ type: 'set', field, value });
  const programs = engines.map((one) => ({
    value: one.id,
    label: one.name,
    disabled: !one.installed,
  }));
  const machines = (data?.machines ?? []).filter((slot) => slot.machine !== '' && slot.on);
  return (
    <ClientContext value={client}>
      <div className="cv-two">
        <div className="cv-field">
          Agent
          <Seg
            label="Agent"
            options={programs.length > 0 ? programs : ENGINES}
            value={form.engine}
            onChange={set('engine')}
          />
        </div>
        {form.engine === 'claude' && (
          <div className="cv-field">
            Model
            <Seg label="Model" options={CLAUDE_MODELS} value={form.model} onChange={set('model')} />
          </div>
        )}
      </div>
      <div className="cv-field">
        Chạy ở
        <Seg
          label="Chạy ở"
          options={whereOptions(machines.map((slot) => slot.machine))}
          value={form.mode}
          onChange={set('mode')}
        />
      </div>
      {accounts.length > 1 && (
        <label>
          Tài khoản
          <select value={form.account} onChange={(e) => set('account')(e.target.value)}>
            <option value="">Đang đăng nhập</option>
            {accounts.map((account) => (
              <option key={account.id} value={account.id}>
                {account.name}
              </option>
            ))}
          </select>
        </label>
      )}
      {note && <small>{note}</small>}
    </ClientContext>
  );
}

/** The Projects to choose from, and a path for any other folder. */
function Folders({
  folders,
  form,
  dispatch,
}: Omit<FieldsProps, 'client' | 'engines'> & {
  folders: readonly string[];
}) {
  // With no Project to press, the path is the only way.
  const [typing, setTyping] = useState(folders.length === 0);
  const setFolder = (path: string) => dispatch({ type: 'set', field: 'folder', value: path });
  return (
    <>
      <div className="cv-chips" role="group" aria-label="Dự án">
        {folders.map((path) => (
          <button
            key={path}
            type="button"
            title={path}
            aria-pressed={form.folder === path}
            style={{ '--face-hue': sessionFaceHue(path) } as CSSProperties}
            onClick={() => setFolder(path)}
          >
            <Icon name="folder" />
            {folderName(path)}
          </button>
        ))}
        <button type="button" aria-expanded={typing} onClick={() => setTyping((old) => !old)}>
          + Thư mục
        </button>
      </div>
      {typing && (
        <span className="cv-beside">
          <input
            value={form.folder}
            onChange={(e) => setFolder(e.target.value)}
            aria-label="Thư mục dự án"
            placeholder="Đường dẫn thư mục dự án"
            autoComplete="off"
            spellCheck={false}
          />
          <Slot name="folder" props={{ engine: form.engine, setFolder }} />
        </span>
      )}
    </>
  );
}

function Body(props: Props) {
  const { client, orchestras, folders, folder } = props;
  const [form, dispatch] = useReducer(formReducer, null, () =>
    startForm('', folder ?? folders[0] ?? ''),
  );
  const { engines, defaults } = useSetup(client, dispatch);
  const create = useCreate(props, form, defaults);
  const set = (field: 'name' | 'task') => (e: { target: { value: string } }) =>
    dispatch({ type: 'set', field, value: e.target.value });
  return (
    <form onSubmit={(event) => void create.submit(event)}>
      <Folders folders={folders} form={form} dispatch={dispatch} />
      <textarea
        rows={3}
        value={form.task}
        onChange={set('task')}
        aria-label="Việc đầu tiên"
        placeholder="Ví dụ: làm trang đặt sân, có lịch và thanh toán"
      />
      <Program client={client} form={form} engines={engines} dispatch={dispatch} />
      <label>
        Tên
        <input
          value={form.name}
          onChange={set('name')}
          maxLength={16}
          autoComplete="off"
          placeholder={`Tự đặt, ví dụ ${suggestedName(orchestras)}`}
        />
      </label>
      {create.error && (
        <p className="cv-error" role="alert">
          {create.error}
        </p>
      )}
      <footer>
        <label className="cv-check">
          <input
            type="checkbox"
            checked={form.remember}
            onChange={(e) => dispatch({ type: 'remember', value: e.target.checked })}
          />
          Nhớ làm mặc định
        </label>
        <button type="submit" className="primary" disabled={create.busy}>
          Tạo
        </button>
      </footer>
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
