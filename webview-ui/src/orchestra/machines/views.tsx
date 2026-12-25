import type {
  OrchestraMachine,
  OrchestraMachinePlan,
  OrchestraMachines,
  OrchestraMachineWork,
} from '../../../../core/src/orchestra.js';

const STATE: Record<OrchestraMachine['state'], string> = {
  awake: 'thức',
  asleep: 'ngủ',
  unknown: 'không rõ',
};

const WORK: Record<OrchestraMachineWork['state'], string> = {
  sending: 'đang gửi',
  running: 'đang làm',
  asking: 'đang hỏi',
  ended: 'đã xong phiên',
  failed: 'không gửi được',
  unknown: 'không rõ',
};

interface ListProps {
  machines?: OrchestraMachines;
  chosen?: string;
  onChoose: (machine: string) => void;
}

export function MachineList({ machines, chosen, onChoose }: ListProps) {
  if (!machines) return <p role="status">Đang hỏi InstaBox…</p>;
  return (
    <>
      {machines.trouble && <p>{machines.trouble}</p>}
      <div className="btns">
        {machines.machines.map((m) => (
          <button
            key={m.machine}
            type="button"
            className={m.machine === chosen ? 'b p' : 'b'}
            aria-pressed={m.machine === chosen}
            onClick={() => onChoose(m.machine)}
          >
            {m.machine} · {STATE[m.state]}
            {m.sessions > 0 && ` · ${m.sessions} việc`}
          </button>
        ))}
      </div>
    </>
  );
}

interface PlanProps {
  plan: OrchestraMachinePlan;
  busy: boolean;
  onYes: () => void;
  onNo: () => void;
}

export function PlanCard({ plan, busy, onYes, onNo }: PlanProps) {
  return (
    <div className="plan" role="group" aria-label="Gửi lên máy cloud">
      <p>
        Gửi lên <b>{plan.machine}</b> (máy đang ngủ sẽ được đánh thức): kho <b>{plan.repo}</b>,
        nhánh <b>{plan.branch}</b>.
      </p>
      <p>
        Máy đẩy kết quả về nhánh <b>{plan.back}</b>.
      </p>
      {plan.commits > 0 && <p>Đẩy {plan.commits} commit lên origin trước.</p>}
      {plan.uncommitted > 0 && <p>{plan.uncommitted} tệp chưa commit ở lại máy này.</p>}
      <div className="btns">
        <button type="button" className="b p" disabled={busy} onClick={onYes}>
          {busy ? 'Đang gửi…' : 'Gửi'}
        </button>
        <button type="button" className="b" disabled={busy} onClick={onNo}>
          Thôi
        </button>
      </div>
    </div>
  );
}

export function WorkLine({ work }: { work: OrchestraMachineWork }) {
  return (
    <div className="work" role="status">
      <b>{work.machine}</b> · {work.branch} · {WORK[work.state]}
      {work.question && <p>{work.question}</p>}
      {work.message && <p>{work.message}</p>}
    </div>
  );
}
