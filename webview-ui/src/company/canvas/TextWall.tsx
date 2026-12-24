/**
 * TextWall: every child side by side with what it prints. The newest children that have a log are
 * followed live; the others show their last lines.
 */

import { memo, useEffect, useMemo, useState, useSyncExternalStore } from 'react';

import type { Orchestra } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { JOB_FACE } from './canvasModel.js';
import { useStopJob } from './useStopJob.js';
import { isActive, type WallCard, wallCards } from './wallCards.js';

/** As many logs as the server lets one page follow (MAX_OPEN_LOGS). */
const LOGS_FOLLOWED = 16;
/** The newest lines a card draws; the whole log is in the child's panel. */
const CARD_LINES = 60;

function useFollowed(client: OrchestraClient, cards: readonly WallCard[]) {
  // One string, so the logs are opened again only when the set changes.
  const followed = cards
    .filter(({ job }) => job.state !== 'wait')
    .slice(0, LOGS_FOLLOWED)
    .map(({ conductor, job }) => `${conductor.id}\n${job.id}`)
    .join('\t');
  useEffect(() => {
    if (followed === '') return;
    const pairs = followed.split('\t').map((pair) => pair.split('\n'));
    for (const [id, jobId] of pairs) client.openLog(id, jobId);
    return () => {
      for (const [id, jobId] of pairs) client.closeLog(id, jobId);
    };
  }, [client, followed]);
}

interface CardProps {
  client: OrchestraClient;
  card: WallCard;
  onShow: (id: string, jobId: string) => void;
}

const Card = memo(function Card({ client, card, onShow }: CardProps) {
  const { conductor, job } = card;
  const log = useSyncExternalStore(
    client.subscribe,
    () => client.getState().logs[card.key],
    () => undefined,
  );
  const { busy, error, stop } = useStopJob(client, conductor.id, job.id);
  const lines = log?.lines.length
    ? log.lines.slice(-CARD_LINES).map((line) => [line.seq, line.text] as const)
    : job.tail.map((text, at) => [at, text] as const);
  const canStop = isActive(job) && !client.getState().readOnly;
  return (
    <li className="cv-wall-card" data-state={job.state}>
      <header>
        <span className="cv-wall-name">{job.title}</span>
        <span className="cv-meta">
          {conductor.name} · {JOB_FACE[job.state].label}
        </span>
        <button type="button" onClick={() => onShow(conductor.id, job.id)}>
          Canvas
        </button>
        {canStop && (
          <button
            type="button"
            aria-label={`Dừng ${job.title}`}
            disabled={busy}
            onClick={() => void stop()}
          >
            Dừng
          </button>
        )}
      </header>
      {/* Newest at the bottom, and the box stays there as lines come in. */}
      <div className="cv-wall-log" role="log" aria-label={`Chữ của ${job.title}`} tabIndex={0}>
        <div>
          {lines.map(([key, text]) => (
            <div key={key}>{text}</div>
          ))}
        </div>
      </div>
      {(error || job.error) && (
        <p className="cv-wall-error" role="alert">
          {error || job.error}
        </p>
      )}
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
  useFollowed(client, cards);
  const tabs = [{ id: null, name: 'Tất cả' }, ...orchestras];
  return (
    <section className="cv-wall" aria-label="Chữ của mọi con">
      <div className="cv-wall-bar">
        {tabs.map(({ id, name }) => (
          <button key={id ?? ''} type="button" aria-pressed={tab === id} onClick={() => setTab(id)}>
            {name}
          </button>
        ))}
        <label>
          <input
            type="checkbox"
            checked={runningOnly}
            onChange={(event) => setRunningOnly(event.target.checked)}
          />
          Chỉ đang chạy
        </label>
      </div>
      {cards.length === 0 ? (
        <p className="cv-wall-empty">
          {runningOnly ? 'Không con nào đang chạy.' : 'Chưa có con nào.'}
        </p>
      ) : (
        <ul className="cv-wall-grid">
          {cards.map((card) => (
            <Card key={card.key} client={client} card={card} onShow={onShow} />
          ))}
        </ul>
      )}
    </section>
  );
}
