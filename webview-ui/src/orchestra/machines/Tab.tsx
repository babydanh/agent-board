import './machines.css';

import { type FormEvent, useState } from 'react';

import type { OrchestraMachinePlan } from '../../../../core/src/orchestra.js';
import type { ConductorProps } from '../features.js';
import { useClient, useTopic } from '../hooks.js';
import { MachineList, PlanCard, WorkLine } from './views.js';
import { WhereRuns } from './WhereRuns.js';

export default function Tab({ orchestra }: ConductorProps) {
  const client = useClient();
  const machines = useTopic('machines', {});
  const work = useTopic('machines.work', { id: orchestra.id });
  const [chosen, setChosen] = useState<string>();
  const [text, setText] = useState('');
  const [plan, setPlan] = useState<OrchestraMachinePlan>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();

  const look = async (event: FormEvent) => {
    event.preventDefault();
    if (!chosen || !text.trim()) return;
    setBusy(true);
    const params = { id: orchestra.id, machine: chosen, text };
    const result = await client.request('machines.plan', params);
    setBusy(false);
    setError(result.ok ? undefined : result.message);
    if (result.ok) setPlan(result.data);
  };
  // A plan is good for one answer, whatever comes of it.
  const give = async (planId: string) => {
    setBusy(true);
    const result = await client.request('machines.give', { planId });
    setBusy(false);
    setPlan(undefined);
    setError(result.ok ? undefined : result.message);
    if (result.ok) setText('');
  };

  return (
    <div className="pane">
      {orchestra.role !== 'worker' && <WhereRuns orchestra={orchestra} />}
      {work.data && <WorkLine work={work.data} />}
      <MachineList machines={machines.data} chosen={chosen} onChoose={setChosen} />
      {plan ? (
        <PlanCard
          plan={plan}
          busy={busy}
          onYes={() => void give(plan.planId)}
          onNo={() => setPlan(undefined)}
        />
      ) : (
        <form onSubmit={(event) => void look(event)}>
          <textarea
            className="fi"
            aria-label="Việc giao cho máy cloud"
            placeholder="Việc giao cho máy cloud…"
            rows={3}
            value={text}
            onChange={(event) => setText(event.target.value)}
          />
          <button type="submit" className="b" disabled={busy || !chosen || !text.trim()}>
            Xem trước
          </button>
        </form>
      )}
      {[error, machines.trouble, work.trouble].filter(Boolean).map((why) => (
        <p key={why} className="err" role="alert">
          {why}
        </p>
      ))}
    </div>
  );
}
