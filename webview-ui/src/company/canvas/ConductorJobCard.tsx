/**
 * ConductorJobCard: a conductor's job on the Board's kanban, in the Board's own card. What it asks
 * is answered right here.
 */

import '../components/kanban.css';

import type { Orchestra } from '../../../../core/src/orchestra.js';
import { Ask } from '../../orchestra/Ask.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { sessionFaceHue } from '../projects/projectTreeView.js';
import { SessionFace } from '../projects/SessionFace.js';
import { CONDUCTOR_FACE, JOB_FACE } from './canvasModel.js';
import type { ConductorCard } from './conductorCards.js';
import { Frame } from './ConductorPane.js';
import type { ConductorTarget } from './conductors.js';
import { plain } from './plain.js';

interface Props {
  card: ConductorCard;
  client: OrchestraClient;
  orchestras: readonly Orchestra[];
  open: boolean;
  onOpen: (target: ConductorTarget) => void;
}

export function ConductorJobCard({ card, client, orchestras, open, onOpen }: Props) {
  const { conductor, job, ask } = card;
  const face = job === undefined ? CONDUCTOR_FACE[conductor.state] : JOB_FACE[job.state];
  const line = ask === undefined && job?.state !== 'wait' ? plain(job?.tail.at(-1) ?? '') : '';
  return (
    <div className="company-card" aria-current={open}>
      <button
        type="button"
        className="kb cursor-pointer"
        onClick={() =>
          onOpen(job === undefined ? { id: conductor.id } : { id: conductor.id, jobId: job.id })
        }
      >
        <span className="kb-face">
          <SessionFace
            mood={face.mood}
            hue={sessionFaceHue(conductor.id)}
            {...(conductor.machine === undefined ? {} : { variant: 'cloud' as const })}
          />
        </span>
        <span className="kb-words">
          <span className="kb-title">{job?.title ?? conductor.name}</span>
          <span className="kb-meta">
            {job !== undefined && <span>{conductor.name}</span>}
            <span className={job?.state === 'failed' ? 'text-danger' : undefined}>
              {face.label}
            </span>
          </span>
          {line && <span className="kb-text">{line}</span>}
        </span>
      </button>
      {ask !== undefined && (
        <Frame client={client} orchestras={orchestras} onOpen={onOpen} className="cv-ask">
          <Ask key={ask.id} orchestraId={conductor.id} ask={ask} />
        </Frame>
      )}
    </div>
  );
}
