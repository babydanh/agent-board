/**
 * PlanPanel: the waiting plan: its parts, their order, machine, model and why. Nothing has started
 * or left the computer; "Chạy" covers exactly what is listed here.
 */

import { useEffect, useState } from 'react';

import type { Orchestra, OrchestraRoutePreview } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { pressedMachines, pushLine } from './planPanel.js';

interface Props {
  client: OrchestraClient;
  orchestra: Orchestra;
}

/** The preview for the choices made so far; asked again when the plan or a choice changes. */
function usePreview(client: OrchestraClient, id: string, planId: string) {
  const [chosen, setChosen] = useState<Record<string, string>>({});
  const [state, setState] = useState<{ preview?: OrchestraRoutePreview; error: string }>({
    error: '',
  });
  useEffect(() => {
    let current = true;
    void client.request('route.preview', { id, machines: chosen }).then((result) => {
      if (!current) return;
      setState(result.ok ? { preview: result.data, error: '' } : { error: result.message });
    });
    return () => {
      current = false;
    };
  }, [client, id, planId, chosen]);
  const move = (jobIds: string[], machine: string) =>
    setChosen((old) => ({ ...old, ...Object.fromEntries(jobIds.map((job) => [job, machine])) }));
  return { ...state, move };
}

export function PlanPanel({ client, orchestra }: Props) {
  const plan = orchestra.plan!;
  const { preview, error, move } = usePreview(client, orchestra.id, plan.planId);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState('');
  const titles = new Map(plan.parts.map((part) => [part.jobId, part.title]));
  const model = orchestra.model ?? 'model mặc định';

  const press = async (shown: OrchestraRoutePreview) => {
    setBusy(true);
    setFailed('');
    const params = { id: orchestra.id, planId: shown.planId, machines: pressedMachines(shown) };
    const result = await client.request('route.run', params);
    // A press that went through takes the panel away.
    if (result.ok) return;
    setBusy(false);
    setFailed(result.message);
  };
  const drop = async () => {
    setBusy(true);
    const result = await client.send({ type: 'dropPlan', id: orchestra.id, planId: plan.planId });
    if (result.ok) return;
    setBusy(false);
    setFailed(result.message);
  };

  return (
    <section className="cv-plan" aria-label={`Kế hoạch của ${orchestra.name}`}>
      <h2>Kế hoạch của {orchestra.name}</h2>
      {!preview && !error && <p role="status">Đang chia việc…</p>}
      <ol>
        {preview?.groups.map((group) => (
          <li key={group.jobIds[0]}>
            <ul>
              {group.jobIds.map((job) => (
                <li key={job}>{titles.get(job)}</li>
              ))}
            </ul>
            <div className="cv-plan-where">
              <select
                aria-label={`Máy cho ${titles.get(group.jobIds[0])}`}
                value={group.machine ?? ''}
                disabled={busy}
                onChange={(event) => move(group.jobIds, event.target.value)}
              >
                <option value="">Máy nhà</option>
                {preview.machines.map((machine) => (
                  <option key={machine} value={machine}>
                    {machine}
                  </option>
                ))}
              </select>
              <small>
                {model} · {group.reason}
              </small>
            </div>
          </li>
        ))}
      </ol>
      {preview && (
        <p className="cv-plan-note">
          {pushLine(preview)}
          {preview.uncommitted > 0 && ` ${preview.uncommitted} tệp chưa commit ở lại đây.`}
          {preview.trouble && ` ${preview.trouble}.`}
        </p>
      )}
      {(error || failed) && (
        <p className="cv-error" role="alert">
          {failed || error}
        </p>
      )}
      <div className="cv-plan-actions">
        <button type="button" disabled={busy} onClick={() => void drop()}>
          Bỏ
        </button>
        <button
          type="button"
          className="primary"
          disabled={busy || !preview}
          onClick={() => preview && void press(preview)}
        >
          Chạy
        </button>
      </div>
    </section>
  );
}
