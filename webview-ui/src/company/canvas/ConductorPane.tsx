/**
 * ConductorPane: everything about the conductors, at the side of the canvas. The parts are
 * Orchestra's own (its styles are scoped to .orchestra-ui, see vite.config.ts); the faces are the
 * Board's.
 */

import '../../orchestra/orchestra.css';

import { type ReactNode, useEffect, useState } from 'react';

import type { Orchestra } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { CreateForm } from '../../orchestra/CreateForm.js';
import { ClientContext, FaceContext, GoContext } from '../../orchestra/hooks.js';
import { Icon } from '../../orchestra/Icon.js';
import { Kanban } from '../../orchestra/Kanban.js';
import { Panel } from '../../orchestra/Panel.js';
import { Slot } from '../../orchestra/slots.js';
import { StopButton } from '../../orchestra/TopBar.js';
import { folderName, info } from '../../orchestra/view.js';
import { sessionFaceHue } from '../projects/projectTreeView.js';
import { SessionFace } from '../projects/SessionFace.js';
import { CONDUCTOR_FACE } from './canvasModel.js';
import type { ConductorTarget } from './conductors.js';

interface Props {
  client: OrchestraClient;
  orchestras: readonly Orchestra[];
  onOpen: (target: ConductorTarget) => void;
}

function Frame({
  client,
  orchestras,
  onOpen,
  className,
  children,
}: Props & { className: string; children: ReactNode }) {
  const face = (look: number) => {
    const conductor = orchestras.find((entry) => entry.look === look);
    if (conductor === undefined) return null;
    return (
      <SessionFace
        mood={CONDUCTOR_FACE[conductor.state].mood}
        hue={sessionFaceHue(conductor.id)}
        {...(conductor.machine === undefined ? {} : { variant: 'cloud' as const })}
      />
    );
  };
  return (
    <ClientContext value={client}>
      <GoContext value={onOpen}>
        <FaceContext value={face}>
          <div className={`orchestra-ui ${className}`}>{children}</div>
        </FaceContext>
      </GoContext>
    </ClientContext>
  );
}

/** The jobs of all conductors in columns, for the kanban view. */
export function ConductorKanban({ target, ...props }: Props & { target: ConductorTarget | null }) {
  const selected = target === null || target === 'all' ? undefined : target;
  return (
    <Frame {...props} className="cv-conductor-kanban">
      <Kanban orchestras={[...props.orchestras]} all selected={selected} onOpen={props.onOpen} />
    </Frame>
  );
}

function Everyone({
  orchestras,
  folder,
  onOpen,
  onClose,
}: Pick<Props, 'orchestras' | 'onOpen'> & { folder: string | null; onClose: () => void }) {
  const [creating, setCreating] = useState(orchestras.length === 0);
  const [searching, setSearching] = useState(false);
  /** The ids there were before a new conductor was made; the one not among them is the new one. */
  const [known, setKnown] = useState<ReadonlySet<string>>();
  const fresh = known && orchestras.find((entry) => !known.has(entry.id));
  const freshId = fresh?.id;
  useEffect(() => {
    if (freshId !== undefined) onOpen({ id: freshId });
  }, [freshId, onOpen]);
  const list = [...orchestras];
  return (
    <aside className="sheet" aria-label="Nhạc trưởng">
      <header>
        <h2>Nhạc trưởng</h2>
        <button type="button" className="x" aria-label="Tìm" onClick={() => setSearching(true)}>
          <Icon name="search" />
        </button>
        <button type="button" className="x" aria-label="Đóng" onClick={onClose}>
          <Icon name="close" />
        </button>
      </header>
      <div className="cv-conductors">
        {orchestras.map((entry) => (
          <button key={entry.id} type="button" onClick={() => onOpen({ id: entry.id })}>
            <span className="cv-figure">
              <SessionFace
                mood={CONDUCTOR_FACE[entry.state].mood}
                hue={sessionFaceHue(entry.id)}
                {...(entry.machine === undefined ? {} : { variant: 'cloud' as const })}
              />
            </span>
            <span className="cv-words">
              <span className="cv-name">{entry.name}</span>
              <span className="cv-meta">
                {folderName(entry.folder)}
                <span className="cv-model">{info(entry)}</span>
              </span>
            </span>
          </button>
        ))}
        {creating ? (
          <CreateForm
            first={orchestras.length === 0}
            folder={folder ?? undefined}
            onCreated={(before) => {
              setKnown(before);
              setCreating(false);
            }}
            onClose={() => setCreating(false)}
          />
        ) : (
          <button type="button" className="b" onClick={() => setCreating(true)}>
            Thêm nhạc trưởng
          </button>
        )}
        <div className="cv-conductor-more">
          <Slot name="titleBar" props={{ orchestra: null }} />
          <Slot name="allView" props={{ orchestras: list }} />
        </div>
      </div>
      {searching && (
        <Slot
          name="search"
          props={{
            onClose: () => setSearching(false),
            onOpen: (target) => {
              setSearching(false);
              onOpen(target);
            },
          }}
        />
      )}
    </aside>
  );
}

export function ConductorPane({
  target,
  folder,
  onClose,
  ...props
}: Props & {
  target: ConductorTarget;
  /** The project the user is at, offered to a new conductor. */
  folder: string | null;
  onClose: () => void;
}) {
  const { orchestras, onOpen } = props;
  const conductor =
    target === 'all' ? undefined : orchestras.find((entry) => entry.id === target.id);
  return (
    <Frame {...props} className="cv-conductor">
      {target === 'all' || conductor === undefined ? (
        <Everyone orchestras={orchestras} folder={folder} onOpen={onOpen} onClose={onClose} />
      ) : (
        <Panel
          orchestra={conductor}
          job={conductor.jobs.find((job) => job.id === target.jobId)}
          onOpen={onOpen}
          onClose={onClose}
          actions={
            (conductor.state === 'running' || conductor.state === 'asking') && (
              <StopButton key={conductor.id} orchestra={conductor} />
            )
          }
        />
      )}
    </Frame>
  );
}
