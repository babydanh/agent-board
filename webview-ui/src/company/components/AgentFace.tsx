/** AgentFace: the coloured face an agent is known by, with the look of what it is doing. */

import { useContext } from 'react';

import { FaceIdsContext } from '../projects/faceIds.js';
import { sessionFaceHue, type SessionFaceMood } from '../projects/projectTreeView.js';
import { SessionFace } from '../projects/SessionFace.js';
import type { DotTone } from './StatusDot.js';

const TONE_MOOD: Readonly<Record<DotTone, SessionFaceMood>> = {
  working: 'work',
  needs: 'waiting',
  idle: 'idle',
  error: 'error',
  done: 'done',
  parked: 'sleep',
  unknown: 'idle',
};

interface Props {
  /** The Board session, herdr pane or cloud session it stands for. */
  id: string;
  tone: DotTone;
  size?: 'sm' | 'md' | 'lg';
  cloud?: boolean;
}

export function AgentFace({ id, tone, size = 'md', cloud = false }: Props) {
  const ids = useContext(FaceIdsContext);
  return (
    <SessionFace
      mood={TONE_MOOD[tone]}
      hue={sessionFaceHue(ids.get(id) ?? id)}
      size={size}
      {...(cloud ? { variant: 'cloud' as const } : {})}
    />
  );
}
