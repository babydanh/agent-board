/**
 * TextWall: every child side by side with what it prints. The newest children that have a log are
 * followed live; the others show their last lines.
 */

import {
  type CSSProperties,
  memo,
  useEffect,
  useMemo,
  useState,
  useSyncExternalStore,
} from 'react';

import type { Orchestra, OrchestraJob } from '../../../../core/src/orchestra.js';
import { draftKey, type OrchestraClient } from '../../orchestra/client.js';
import { Icon } from '../components/Icon.js';
import { sessionFaceHue } from '../projects/projectTreeView.js';
import { SessionFace } from '../projects/SessionFace.js';
import { conductorFaceId, JOB_FACE } from './canvasModel.js';
import { childName } from './childName.js';
import { stateWords, waitsFor } from './jobWords.js';
import { HOME_NAME } from './machines.js';
import { bulleted, plain } from './plain.js';
import { useStopJob } from './useStopJob.js';
import { followedKeys, inTreeOrder, wallCards } from './wallCards.js';

/** The newest lines a card draws; the whole log is in the child's panel. */
const CARD_LINES = 60;

interface CardProps {
  client: OrchestraClient;
  id: string;
  job: OrchestraJob;
  /** For whom or what a waiting one waits. */
  waits: string | undefined;
  follow: boolean;
  onShow: (id: string, jobId: string) => void;
}

// Each card opens its own log, so one child changing state leaves the other logs as they are.
const Card = memo(function Card({ client, id, job, waits, follow, onShow }: CardProps) {
  const jobId = job.id;
  useEffect(() => {
    if (!follow) return;
    client.openLog(id, jobId);
    return () => client.closeLog(id, jobId);
  }, [client, id, jobId, follow]);
  const log = useSyncExternalStore(
    client.subscribe,
    () => client.getState().logs[draftKey(id, jobId)],
    () => undefined,
  );
  const { busy, error, stop } = useStopJob(client, id, job);
  // A stopped child's last words are the engine's refusal, not its work.
  const printed =
    job.state === 'stopped'
      ? []
      : log?.lines.length
        ? log.lines.slice(-CARD_LINES).map((line) => [line.seq, bulleted(line.text)] as const)
        : job.tail.map((text, at) => [at, plain(text)] as const);
  // One that has not started says in its box what it waits for.
  const lines =
    printed.length || job.state !== 'wait' ? printed : [[0, stateWords(job, waits)] as const];
  const hue = sessionFaceHue(conductorFaceId(id, jobId));
  // One that waits or asks is stopped from its card on the canvas.
  const canStop = job.state === 'run' && !client.getState().readOnly;
  return (
    <li className="cv-wall-card" data-state={job.state}>
      <header>
        <span className="cv-wall-face" style={{ '--face-hue': hue } as CSSProperties}>
          <SessionFace mood={JOB_FACE[job.state].mood} hue={hue} />
        </span>
        <span className="cv-wall-name">
          <b>{childName(id, jobId)}</b>
          <small title={job.task}>{job.title}</small>
        </span>
        <span className="cv-wall-machine">
          <Icon name={job.machine ? 'cloud' : 'monitor'} />
          <span>{job.machine ?? HOME_NAME}</span>
        </span>
      </header>
      {/* Newest at the bottom, and the box stays there as lines come in. Not read out as it
          grows: many cards print at once. */}
      <div
        className="cv-wall-log"
        role="log"
        aria-live="off"
        aria-label={`Chữ của ${childName(id, jobId)}`}
        tabIndex={0}
      >
        <div>
          {lines.map(([key, text]) => (
            <div key={key}>{text}</div>
          ))}
        </div>
      </div>
      <footer>
        <i aria-hidden="true" />
        <span className="cv-wall-state" role={error ? 'alert' : undefined}>
          {error || stateWords(job, waits)}
        </span>
        <button
          type="button"
          aria-label={`Xem ${childName(id, jobId)} trên canvas`}
          onClick={() => onShow(id, jobId)}
        >
          Canvas
        </button>
        {canStop && (
          <button
            type="button"
            aria-label={`Dừng ${childName(id, jobId)}`}
            disabled={busy}
            onClick={() => void stop()}
          >
            Dừng
          </button>
        )}
      </footer>
    </li>
  );
});

interface Props {
  client: OrchestraClient;
  orchestras: readonly Orchestra[];
  /** Shows the child on the canvas, with its panel. */
  onShow: (id: string, jobId: string) => void;
}

export function TextWall({ client, orchestras, onShow }: Props) {
  const [chosen, setTab] = useState<string | null>(null);
  const [runningOnly, setRunningOnly] = useState(false);
  // A removed conductor's tab falls back to all of them.
  const tab = orchestras.some((entry) => entry.id === chosen) ? chosen : null;
  const cards = useMemo(
    () => wallCards(orchestras, tab, runningOnly),
    [orchestras, tab, runningOnly],
  );
  const followed = followedKeys(cards);
  const tabs = [{ id: null, name: 'Tất cả' }, ...inTreeOrder(orchestras)];
  return (
    <section className="cv-wall" aria-label="Chữ của mọi con">
      <div className="cv-wall-bar">
        <div className="cv-wall-tabs">
          {tabs.map(({ id, name }) => (
            <button
              key={id ?? ''}
              type="button"
              aria-pressed={tab === id}
              onClick={() => setTab(id)}
            >
              {name}
            </button>
          ))}
        </div>
        <button
          type="button"
          className="cv-wall-only"
          aria-pressed={runningOnly}
          onClick={() => setRunningOnly((old) => !old)}
        >
          Chỉ đang chạy
        </button>
      </div>
      {cards.length === 0 ? (
        <p className="cv-wall-empty">
          {runningOnly ? 'Không con nào đang chạy.' : 'Chưa có con nào.'}
        </p>
      ) : (
        <ul className="cv-wall-grid">
          {cards.map(({ key, conductor, job }) => (
            <Card
              key={key}
              client={client}
              id={conductor.id}
              job={job}
              waits={waitsFor(conductor, job)}
              follow={followed.has(key)}
              onShow={onShow}
            />
          ))}
        </ul>
      )}
    </section>
  );
}
