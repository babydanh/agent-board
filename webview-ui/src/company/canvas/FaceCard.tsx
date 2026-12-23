import { type CSSProperties, memo } from 'react';

import type { AgentMenuRequest, AgentMenuSubject } from '../agentMenu.js';
import { SessionFace } from '../projects/SessionFace.js';
import { useSessionHover } from '../projects/sessionHover.js';
import { SessionHoverCard } from '../projects/SessionHoverCard.js';
import { useAgentMenuGestures } from '../useAgentMenuGestures.js';
import type { Box } from './canvasLayout.js';
import type { CanvasFace, CanvasWork } from './canvasModel.js';
import { sameValue } from './canvasSame.js';

const at = (box: Box): CSSProperties => ({
  left: box.x,
  top: box.y,
  width: box.width,
  height: box.height,
});

const spoken = (...parts: (string | null)[]) => parts.filter(Boolean).join(', ');

type OpenMenu = (request: AgentMenuRequest) => void;

/** A conductor's face has no Board menu: a right click opens it, as a press does. */
function useFaceGestures(
  menu: AgentMenuSubject | null,
  onMenu: OpenMenu,
  onOpen: () => void,
  onPress: () => void,
) {
  const none: AgentMenuSubject = { kind: 'sleeping', paneId: '', drawer: null };
  return useAgentMenuGestures<HTMLButtonElement>(
    menu ?? none,
    menu === null ? onOpen : onMenu,
    onPress,
  );
}

interface FaceProps {
  face: CanvasFace;
  menu: AgentMenuSubject | null;
  onOpen: (face: CanvasFace) => void;
  onMenu: OpenMenu;
}

function HoverCard({ face, anchor }: { face: CanvasFace; anchor: DOMRect | null }) {
  if (anchor === null || face.subject.kind !== 'node') return null;
  return (
    <SessionHoverCard
      node={face.subject.node}
      anchor={anchor}
      stateLabel={face.stateLabel}
      running={face.mood === 'work'}
    />
  );
}

/** An agent on the canvas: its face, its name, what it runs on and what it says right now. */
export const FaceCard = memo(function FaceCard({
  face,
  menu,
  size,
  box,
  onOpen,
  onMenu,
}: FaceProps & { size: 'lead' | 'face' | 'sub'; box: Box }) {
  const hover = useSessionHover(true);
  const gestures = useFaceGestures(menu, onMenu, () => onOpen(face), hover.bind.onPointerLeave);
  return (
    <>
      <button
        type="button"
        className={`cv-face cv-face--${size}`}
        style={at(box)}
        data-mood={face.mood}
        data-key={face.id}
        aria-pressed={face.selected}
        aria-label={spoken(face.name, face.stateLabel, face.model, face.live)}
        onClick={() => onOpen(face)}
        {...gestures}
        {...hover.bind}
      >
        <span className="cv-figure">
          <SessionFace
            mood={face.mood}
            hue={face.hue}
            {...(face.cloud ? { variant: 'cloud' as const } : {})}
          />
        </span>
        <span className="cv-words">
          <span className="cv-name">{face.name}</span>
          <span className="cv-meta">
            <span className="cv-state">{face.stateLabel}</span>
            {face.model !== null && <span className="cv-model">{face.model}</span>}
          </span>
          {face.live !== null && <span className="cv-live">{face.live}</span>}
        </span>
      </button>
      <HoverCard face={face} anchor={hover.anchor} />
    </>
  );
}, sameValue);

/** An agent at rest: its little face in the strip at the foot of its project. */
export const RestingFace = memo(function RestingFace({ face, menu, onOpen, onMenu }: FaceProps) {
  const hover = useSessionHover(true);
  const gestures = useFaceGestures(menu, onMenu, () => onOpen(face), hover.bind.onPointerLeave);
  return (
    <>
      <button
        type="button"
        className="cv-rest"
        title={face.subject.kind === 'node' ? undefined : face.name}
        aria-label={spoken(face.name, face.stateLabel)}
        onClick={() => onOpen(face)}
        {...gestures}
        {...hover.bind}
      >
        <span className="cv-figure">
          <SessionFace
            mood={face.mood}
            hue={face.hue}
            {...(face.cloud ? { variant: 'cloud' as const } : {})}
          />
        </span>
      </button>
      <HoverCard face={face} anchor={hover.anchor} />
    </>
  );
}, sameValue);

export const WorkCard = memo(function WorkCard({
  work,
  menu,
  box,
  onOpen,
  onMenu,
}: {
  work: CanvasWork;
  menu: AgentMenuSubject;
  box: Box;
  onOpen: (work: CanvasWork) => void;
  onMenu: OpenMenu;
}) {
  const gestures = useAgentMenuGestures<HTMLButtonElement>(menu, onMenu);
  return (
    <button
      type="button"
      className="cv-work"
      style={at(box)}
      data-lane={work.lane}
      title={work.text}
      aria-label={spoken('Việc', work.text, work.stateLabel)}
      onClick={() => onOpen(work)}
      {...gestures}
    >
      <span className="cv-work-text">{work.text}</span>
      <span className="cv-state">{work.stateLabel}</span>
    </button>
  );
}, sameValue);
