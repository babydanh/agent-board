/** A conductor on the canvas: who it is, how its children fare, and the two things done to them. */

import { type CSSProperties, memo } from 'react';

import { Icon } from '../components/Icon.js';
import { SessionFace } from '../projects/SessionFace.js';
import type { Box } from './canvasLayout.js';
import type { CanvasFace } from './canvasModel.js';
import { faceLook } from './canvasModel.js';
import { sameValue } from './canvasSame.js';

interface Props {
  face: CanvasFace;
  /** How far the work it gave is; it stands where only "so many run" would. */
  progress?: string;
  /** How a worker stands, in the words of its tile. */
  stands?: string;
  box: Box;
  readOnly: boolean;
  onOpen: (face: CanvasFace) => void;
  /** Stops the whole orchestra. */
  onHalt: (face: CanvasFace) => void;
  /** Opens or closes the branch below a project. */
  onToggle?: (face: CanvasFace) => void;
}

export const LeadCard = memo(function LeadCard(props: Props) {
  const { face, progress, stands, box, readOnly, onOpen, onHalt, onToggle } = props;
  const { main, aside } = face.called ?? { main: face.name };
  const tier = face.tier ?? 'Điều phối';
  const kids = face.kids ?? [];
  const running = kids.filter((kid) => kid.state === 'run').length;
  const open = kids.some((kid) => ['wait', 'run', 'ask'].includes(kid.state));
  // What it asks cannot wait to be opened; one with nothing running says what it did last.
  // Its own wait or trouble first, then a child's, then how many run. A failed child is news
  // only while it works.
  const own = face.mood === 'waiting' || face.mood === 'error';
  const stuck = kids.some(
    (kid) => kid.state === 'ask' || (kid.state === 'failed' && face.mood === 'work'),
  );
  const busy = progress ?? (running > 0 ? `${running} con đang chạy` : face.stateLabel);
  const said = stands ?? (own ? face.stateLabel : stuck ? 'chờ bạn' : busy);
  const resting = face.mood !== 'waiting' && running === 0;
  const unused = resting && face.live === null && kids.length === 0;
  const asks = face.mood === 'waiting' && (running === 0 || face.speaks === true);
  // What it asks comes first; else what its work changed, else what it said last.
  const saidLast = unused ? 'Chưa giao việc' : resting || asks ? face.live : null;
  const line = asks ? saidLast : (face.changes ?? saidLast);
  return (
    <div
      className="cv-lead"
      data-mood={face.mood}
      data-selected={face.selected}
      style={
        {
          left: box.x,
          top: box.y,
          width: box.width,
          height: box.height,
          '--face-hue': face.hue,
        } as CSSProperties
      }
    >
      <button
        type="button"
        className="cv-lead-open"
        data-key={face.id}
        aria-pressed={face.selected}
        aria-label={[main, aside, tier, said, face.model, face.live].filter(Boolean).join(', ')}
        title={face.live ?? undefined}
        onClick={() => onOpen(face)}
      >
        <span className="cv-figure">
          <SessionFace mood={face.mood} hue={face.hue} {...faceLook(face)} />
        </span>
        <span className="cv-words">
          <span className="cv-name">{main}</span>
          {aside && (
            <span className="cv-knows" title={aside}>
              {aside}
            </span>
          )}
          {/* Where its project is plugged in, as the mock-up draws it. */}
          <span className="cv-plug" aria-hidden="true" />
          {tier !== '' && (
            <span className="cv-role">
              <Icon name="users" />
              {tier}
            </span>
          )}
          <span className="cv-meta">
            <span className="cv-state">{said}</span>
          </span>
          {line !== null && <span className="cv-live">{line}</span>}
        </span>
      </button>
      <div className="cv-lead-foot">
        {face.branch !== undefined && (
          <button
            type="button"
            className="cv-branch"
            aria-expanded={face.branch.open}
            aria-label={`${face.branch.open ? 'Thu' : 'Mở'} nhánh ${face.name}`}
            onClick={() => onToggle?.(face)}
          >
            {face.branch.count} thợ
          </button>
        )}
        {kids.length > 0 && (
          <span className="cv-kids" title={`${kids.length} con`}>
            {kids.slice(0, 6).map((kid) => (
              <i
                key={kid.id}
                className="cv-kid"
                data-state={kid.state}
                style={{ '--face-hue': kid.hue } as CSSProperties}
              />
            ))}
            {face.branch === undefined && <em>{kids.length} con</em>}
          </span>
        )}
        {!readOnly && (
          <>
            <button
              type="button"
              aria-label={`Giao thêm việc cho ${face.name}`}
              title="Giao thêm việc"
              className={unused ? 'cv-give' : undefined}
              onClick={() => onOpen(face)}
            >
              {unused ? 'Giao việc' : '+'}
            </button>
            {kids.length > 0 && (
              <button
                type="button"
                className="cv-power"
                disabled={!open}
                aria-label={`Tắt cả đàn của ${face.name}`}
                title="Tắt cả đàn"
                onClick={() => onHalt(face)}
              >
                ⏻
              </button>
            )}
          </>
        )}
      </div>
    </div>
  );
}, sameValue);
