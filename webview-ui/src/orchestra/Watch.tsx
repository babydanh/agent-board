/** Watch: what goes on below a conductor: who does what, what waits for the user, its last words. */

import type { JobState, Orchestra } from '../../../core/src/orchestra.js';
import { peersOf } from '../company/canvas/canvasModel.js';
import { plain } from '../company/canvas/plain.js';
import { Rich } from '../company/canvas/Rich.js';
import { lastAsked, ROLES } from '../company/canvas/roles.js';
import { Ask } from './Ask.js';
import { type PanelTarget, useOrchestra } from './hooks.js';
import { info, JOB_WORD } from './view.js';

const LOOK: Record<Orchestra['state'], JobState> = {
  idle: 'wait',
  running: 'run',
  asking: 'ask',
  error: 'failed',
  signed_out: 'failed',
};

/** Whoever stands right below it; a project without a head named belongs to the only one. */
function below(all: readonly Orchestra[], o: Orchestra): Orchestra[] {
  const head = all.find((one) => one.role === 'lead')?.id;
  return all.filter((one) => one.id !== o.id && (one.parent ?? head) === o.id);
}

interface RowProps {
  look: JobState;
  name: string;
  line: string;
  onOpen: () => void;
}

function Row({ look, name, line, onOpen }: RowProps) {
  return (
    <div className={look}>
      <button type="button" className="w" onClick={onOpen}>
        <i className="st" aria-hidden="true" />
        <span>
          <b>{name}</b>
          <small>{line}</small>
        </span>
      </button>
    </div>
  );
}

export function Watch({
  orchestra: o,
  onOpen,
}: {
  orchestra: Orchestra;
  onOpen: (target: PanelTarget) => void;
}) {
  const all = useOrchestra((s) => s.orchestras);
  const under = below(all, o);
  const peers = new Set([...peersOf(under, all).values()].flat());
  // A job handed on is told by the one who does it.
  const own = o.jobs.filter((job) => !under.some((one) => one.id === job.to));
  const last = o.chat.filter((item) => item.kind === 'text' || item.kind === 'error').at(-1);
  return (
    <div className="log talk" role="region" aria-label="Theo dõi" tabIndex={0}>
      {o.plan && (
        <div className="r">
          <b>Kế hoạch {o.plan.parts.length} phần chờ bạn bấm chạy</b>
          {o.plan.goal && `\n${o.plan.goal}`}
        </div>
      )}
      {o.ask && <Ask key={o.ask.id} orchestraId={o.id} ask={o.ask} />}
      {under.map((one) => {
        const name = peers.has(one) ? `${one.name} (${ROLES.peer.toLowerCase()})` : one.name;
        const doing = one.jobs.find((job) => job.state === 'ask' || job.state === 'run');
        const line = [info(one), doing?.title ?? lastAsked(one)?.slice(0, 80)]
          .filter(Boolean)
          .join(' · ');
        const open = () => onOpen({ id: one.id });
        return <Row key={one.id} look={LOOK[one.state]} name={name} line={line} onOpen={open} />;
      })}
      {own.map((job) => {
        const line = [JOB_WORD[job.state], plain(job.tail.at(-1) ?? '')].filter(Boolean);
        const open = () => onOpen({ id: o.id, jobId: job.id });
        return (
          <Row
            key={job.id}
            look={job.state}
            name={job.title}
            line={line.join(' · ')}
            onOpen={open}
          />
        );
      })}
      {under.length + own.length === 0 && !o.plan && (
        <div className="r">Chưa có việc nào. Giao ở dưới, ai làm tới đâu hiện ở đây.</div>
      )}
      {last && last.kind !== 'job' && (
        <div className={last.kind === 'error' ? 'r err' : 'r'}>
          {last.kind === 'text' ? <Rich text={last.text} /> : plain(last.text)}
        </div>
      )}
    </div>
  );
}
