/**
 * ConductorJobCard: a conductor's job on the Board's kanban, in the Board's own card. What it asks
 * is answered right here.
 */

import type { Orchestra } from '../../../../core/src/orchestra.js';
import { Ask } from '../../orchestra/Ask.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { sessionFaceHue } from '../projects/projectTreeView.js';
import { SessionFace } from '../projects/SessionFace.js';
import { CONDUCTOR_FACE, JOB_FACE } from './canvasModel.js';
import type { ConductorCard } from './conductorCards.js';
import { Frame } from './ConductorPane.js';
import type { ConductorTarget } from './conductors.js';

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
  const line = ask === undefined && job?.state !== 'wait' ? job?.tail.at(-1) : undefined;
  return (
    <div className="company-card" aria-current={open}>
      <button
        type="button"
        className="flex w-full cursor-pointer items-start gap-2 p-2 text-left"
        onClick={() =>
          onOpen(job === undefined ? { id: conductor.id } : { id: conductor.id, jobId: job.id })
        }
      >
        <span className="flex h-5 shrink-0 items-center">
          <SessionFace
            mood={face.mood}
            hue={sessionFaceHue(conductor.id)}
            {...(conductor.machine === undefined ? {} : { variant: 'cloud' as const })}
          />
        </span>
        <span className="min-w-0 flex-1">
          <span className="line-clamp-2 text-sm font-medium leading-[1.3] text-text">
            {job?.title ?? conductor.name}
          </span>
          <span className="block truncate text-2xs text-text-muted">
            {job === undefined ? face.label : `${conductor.name}, ${face.label}`}
          </span>
          {line !== undefined && (
            <span className="line-clamp-2 break-words text-2xs text-text-muted">{line}</span>
          )}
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
