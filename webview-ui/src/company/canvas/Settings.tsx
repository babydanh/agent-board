/** Settings: whether the programs are ready, what a new session starts from, the app's switches. */

import { useEffect, useState } from 'react';

import type { OrchestraDefaults, OrchestraEngineInfo } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { Dialog } from './Dialog.js';
import { CLAUDE_MODELS } from './newSession.js';

interface Props {
  client: OrchestraClient;
  onClose: () => void;
}

/** The saved defaults, written back on every change. */
function useDefaults(client: OrchestraClient) {
  const [state, setState] = useState<{ defaults?: OrchestraDefaults; error: string }>({
    error: '',
  });
  useEffect(() => {
    void client.request('defaults.read', {}).then((result) => {
      setState(result.ok ? { defaults: result.data, error: '' } : { error: result.message });
    });
  }, [client]);
  const change = async (next: OrchestraDefaults) => {
    const before = state.defaults;
    setState({ defaults: next, error: '' });
    const result = await client.request('defaults.write', next);
    if (!result.ok) setState({ defaults: before, error: result.message });
  };
  return { ...state, change };
}

function Ready({ client }: { client: OrchestraClient }) {
  const [engines, setEngines] = useState<OrchestraEngineInfo[]>();
  useEffect(() => {
    void client.request('engines.list', {}).then((result) => {
      setEngines(result.ok ? result.data.engines : []);
    });
  }, [client]);
  return (
    <section>
      <h3>Sẵn sàng</h3>
      {engines === undefined && <p>Đang kiểm tra…</p>}
      <ul className="cv-ready">
        {engines?.map((engine) => (
          <li key={engine.id} data-ready={engine.installed}>
            <span>{engine.name}</span>
            <span>{engine.installed ? (engine.version ?? 'đã cài') : 'chưa cài'}</span>
            {engine.note && <small>{engine.note}</small>}
          </li>
        ))}
      </ul>
    </section>
  );
}

function Session({
  defaults,
  change,
}: {
  defaults: OrchestraDefaults;
  change: (next: OrchestraDefaults) => Promise<void>;
}) {
  const engine = defaults.engine ?? 'claude';
  return (
    <section>
      <h3>Mặc định phiên mới</h3>
      <div className="cv-fields">
        <label>
          Chạy bằng
          <select
            value={engine}
            onChange={(e) => {
              // A model or account of the other program means nothing to this one.
              const { askPlan, keepAwake } = defaults;
              const next = e.target.value === 'omp' ? 'omp' : 'claude';
              void change({ askPlan, keepAwake, engine: next });
            }}
          >
            <option value="claude">Claude Code</option>
            <option value="omp">omp</option>
          </select>
        </label>
        {engine === 'claude' && (
          <label>
            Model
            <select
              value={defaults.model ?? ''}
              onChange={(e) => void change({ ...defaults, model: e.target.value || undefined })}
            >
              {CLAUDE_MODELS.map(({ value, label }) => (
                <option key={value} value={value}>
                  {label}
                </option>
              ))}
            </select>
          </label>
        )}
      </div>
      <label className="cv-check">
        <input
          type="checkbox"
          checked={defaults.askPlan}
          onChange={(e) => void change({ ...defaults, askPlan: e.target.checked })}
        />
        Hỏi trước khi chia việc sang máy khác
      </label>
      <label className="cv-check">
        <input
          type="checkbox"
          checked={defaults.keepAwake}
          onChange={(e) => void change({ ...defaults, keepAwake: e.target.checked })}
        />
        Giữ máy thức khi còn con đang chạy
      </label>
    </section>
  );
}

export function Settings({ client, onClose }: Props) {
  const { defaults, error, change } = useDefaults(client);
  return (
    <Dialog client={client} title="Cài đặt" onClose={onClose}>
      <Ready client={client} />
      {defaults && <Session defaults={defaults} change={change} />}
      {error && (
        <p className="cv-error" role="alert">
          {error}
        </p>
      )}
    </Dialog>
  );
}
