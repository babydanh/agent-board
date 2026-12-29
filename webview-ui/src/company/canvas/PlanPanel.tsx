/**
 * PlanPanel: asks the server about the waiting plan and sends what is pressed. Nothing has started
 * or left the computer; "Chạy" covers exactly what is listed.
 */

import { useEffect, useState } from 'react';

import type { Orchestra, OrchestraRoutePreview } from '../../../../core/src/orchestra.js';
import type { Command, OrchestraClient } from '../../orchestra/client.js';
import {
  covers,
  type PlanChoices,
  type PlanReasons,
  pressedMachines,
  previewKey,
  reasonsOf,
} from './planRows.js';
import { PlanView } from './PlanView.js';
import { useRoute } from './route.js';

interface Props {
  client: OrchestraClient;
  orchestra: Orchestra;
  onClose: () => void;
  /** Told what the server answered, for the cards on the canvas. */
  onReasons: (why: PlanReasons) => void;
  /** What was chosen for this plan before, and where it is kept. */
  choices?: PlanChoices;
  onChoices?: (choices: PlanChoices) => void;
}

/** The preview for the choices made so far; asked again when the plan or a choice changes. */
function usePreview(
  client: OrchestraClient,
  id: string,
  plan: string,
  before: Record<string, string> = {},
) {
  const [chosen, setChosen] = useState(before);
  // Counts the asks after a refused press: the machines have changed.
  const [again, setAgain] = useState(0);
  const asked = `${plan} ${again} ${JSON.stringify(chosen)}`;
  const [state, setState] = useState<{
    preview?: OrchestraRoutePreview;
    error: string;
    /** What this answer was asked with. */
    asked?: string;
  }>({ error: '' });
  useEffect(() => {
    let current = true;
    void client.request('route.preview', { id, machines: chosen }).then((result) => {
      if (!current) return;
      setState(
        result.ok ? { preview: result.data, error: '', asked } : { error: result.message, asked },
      );
    });
    return () => {
      current = false;
    };
  }, [client, id, chosen, asked]);
  /** `null` leaves those parts to the app again. */
  const move = (jobIds: string[], machine: string | null) =>
    setChosen((old) => {
      const next = { ...old };
      for (const job of jobIds) {
        if (machine === null) delete next[job];
        else next[job] = machine;
      }
      return next;
    });
  const fresh = state.asked === asked;
  return { ...state, chosen, fresh, move, refresh: () => setAgain((n) => n + 1) };
}

/** The models picked, without the ones left as they are. */
const picked = (models: Record<string, string>) =>
  Object.fromEntries(Object.entries(models).filter(([, model]) => model !== ''));

export function PlanPanel(props: Props) {
  const { client, orchestra, onClose, onReasons, choices, onChoices } = props;
  const plan = orchestra.plan!;
  // A part taken out leaves the same plan: the parts that are left are what was asked about.
  // Nor does it outlive a change of where work runs or of a machine's switch.
  const route = useRoute();
  const where = `${route?.mode} ${JSON.stringify(route?.slots)}`;
  const asked = previewKey(plan, where, client.getState().connection);
  const { preview, error, chosen, fresh, move, refresh } = usePreview(
    client,
    orchestra.id,
    asked,
    choices?.machines,
  );
  useEffect(() => {
    if (preview) onReasons(reasonsOf(preview));
  }, [preview, onReasons]);
  const [models, setModels] = useState(choices?.models ?? {});
  useEffect(() => onChoices?.({ machines: chosen, models }), [chosen, models, onChoices]);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState('');

  const refused = (message: string) => {
    setBusy(false);
    setFailed(message);
    refresh();
  };
  const run = async (shown: OrchestraRoutePreview) => {
    setBusy(true);
    setFailed('');
    const result = await client.request('route.run', {
      id: orchestra.id,
      planId: shown.planId,
      machines: pressedMachines(shown),
      seen: shown.seen ?? '',
      models: picked(models),
    });
    // A press that went through takes the panel away.
    if (!result.ok) refused(result.message);
  };
  const send = async (command: Command) => {
    setBusy(true);
    setFailed('');
    const result = await client.send(command);
    if (result.ok) setBusy(false);
    else refused(result.message);
  };
  const about = { id: orchestra.id, planId: plan.planId };

  return (
    <PlanView
      id={orchestra.id}
      name={orchestra.name}
      goal={plan.goal}
      project={orchestra.folder.split(/[\\/]/).filter(Boolean).at(-1) ?? orchestra.folder}
      parts={plan.parts}
      preview={preview}
      omp={orchestra.engine === 'omp'}
      machines={chosen}
      models={models}
      busy={busy}
      ready={fresh && !!preview && covers(preview, plan)}
      error={failed || error}
      onMachine={move}
      onModel={(job, model) => setModels((old) => ({ ...old, [job]: model }))}
      onDrop={(jobId) => void send({ type: 'dropPart', ...about, jobId })}
      onRun={() => preview && void run(preview)}
      onDiscard={() => void send({ type: 'dropPlan', ...about })}
      onClose={onClose}
    />
  );
}
