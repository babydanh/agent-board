/**
 * DeskPage, "Bàn trả lời": the queue of everything that waits for the user, and one item of it
 * large. A card on the canvas beside the tile of who asks, or a page of its own.
 */

import './desk.css';

import {
  type CSSProperties,
  type KeyboardEvent,
  useCallback,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from 'react';

import type { Orchestra } from '../../../../core/src/orchestra.js';
import { Icon } from '../components/Icon.js';
import { SessionFace } from '../projects/SessionFace.js';
import { useNow } from '../useNow.js';
import { DeskItem } from './DeskItem.js';
import {
  type Desk,
  deskCount,
  type DeskEntry,
  deskGroups,
  EMPTY_DRAFT,
  keyChoice,
  metaOf,
  type Suggested,
  whoOf,
} from './deskQueue.js';
import { lookOf, namesOf, optionWords, titleLine } from './deskWords.js';
import { PlanPanel } from './PlanPanel.js';
import type { PlanChoices, PlanReasons } from './planRows.js';
import { RouteProvider } from './routeContext.js';

/** Every answer that would be given, to be read before it is. */
export function SuggestedCheck({
  answers,
  onSend,
  onCancel,
}: {
  answers: readonly Suggested[];
  onSend: () => void;
  onCancel: () => void;
}) {
  return (
    <section className="cv-desk-item" aria-label="Theo đề xuất hết">
      <h2>Các câu trả lời sẽ gửi</h2>
      <ul className="cv-desk-check">
        {answers.map(({ entry, value }) => {
          const { label, hint } = entry.options.find((option) => option.value === value)!;
          return (
            <li key={entry.id}>
              <small>{whoOf(entry)}</small>
              <p>{titleLine(entry)}</p>
              <b>{optionWords(label).text}</b>
              {hint && <small>{hint}</small>}
            </li>
          );
        })}
      </ul>
      <div className="cv-desk-actions">
        <button type="button" className="cv-desk-b" data-first="true" onClick={onSend}>
          Gửi các câu này
        </button>
        <button type="button" className="cv-desk-b" onClick={onCancel}>
          Thôi
        </button>
      </div>
    </section>
  );
}

interface Props {
  desk: Desk;
  orchestras: readonly Orchestra[];
  /** The server's list has come. */
  loaded: boolean;
  /** Why it cannot be read. */
  trouble: string;
  /** A card on the canvas. */
  beside: boolean;
  /** The user picked an item: the canvas goes to who asks it. */
  onFind?: () => void;
  /** Turns the page into a card and back; without it, the window is too narrow for one. */
  onBeside?: () => void;
  onClose: () => void;
  /** To a session that waits but is no conductor's: it is answered where it runs. */
  onElsewhere?: () => void;
  onReasons: (why: PlanReasons) => void;
}

/** The waiting plan of the conductor that asks, with its own buttons. */
function Plan({
  desk,
  entry,
  orchestras,
  onReasons,
}: Pick<Props, 'desk' | 'orchestras' | 'onReasons'> & { entry: DeskEntry }) {
  const owner = orchestras.find((one) => one.id === entry.owner);
  const { planId = '' } = entry;
  const keep = useCallback(
    (choices: PlanChoices) => desk.keepPlan(planId, choices),
    [desk, planId],
  );
  if (owner?.plan === undefined || owner.plan.planId !== planId)
    return <p role="status">Đang mở kế hoạch…</p>;
  return (
    <RouteProvider client={desk.client}>
      {/* desk.css hides its close button: "Để sau" does that here. */}
      <PlanPanel
        client={desk.client}
        orchestra={owner}
        onClose={() => {}}
        onReasons={onReasons}
        choices={desk.planOf(planId)}
        onChoices={keep}
      />
    </RouteProvider>
  );
}

export function DeskPage(props: Props) {
  const { desk, orchestras, loaded, trouble, beside, onBeside, onElsewhere, onReasons } = props;
  const { onFind } = props;
  const { entries, shown, drafts, held, unsent } = useSyncExternalStore(
    desk.subscribe,
    desk.getState,
    desk.getState,
  );
  const now = useNow();
  const root = useRef<HTMLElement>(null);
  // What was put up for reading is what gets sent, whatever arrives meanwhile.
  const [checking, setChecking] = useState<readonly Suggested[] | null>(null);
  // Nothing of it waits any more: what comes next is not covered by an old list.
  if (checking && !checking.some(({ entry: { id } }) => entries.some((one) => one.id === id)))
    setChecking(null);
  // The keys count at once on the page; a card leaves the keyboard where it is.
  useEffect(() => {
    if (!beside) root.current?.focus({ preventScroll: true });
  }, [beside]);
  // As a strip, the queue may have the shown one out of sight.
  useEffect(() => {
    root.current
      ?.querySelector('nav [aria-current]')
      ?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }, [shown]);
  if (desk.client.getState().readOnly) return null;

  const entry = entries.find((one) => one.id === shown);
  const suggested = desk.suggested();
  const press = (event: KeyboardEvent) => {
    if (!entry || checking) return;
    const { key, altKey, ctrlKey, metaKey, repeat } = event;
    const target = event.target as HTMLInputElement;
    const act = keyChoice({ key, altKey, ctrlKey, metaKey, repeat, target }, entry);
    if (!act) return;
    event.preventDefault();
    if (desk.isUnread()) return;
    if ('choose' in act) desk.choose(act.choose);
    else void desk.send();
  };
  const pick = (id: string) => {
    setChecking(null);
    desk.show(id);
    onFind?.();
    // So that the next Enter sends, and does not press this row again.
    root.current?.focus({ preventScroll: true });
  };
  const waits = deskCount(entries);
  const look = entry && lookOf(entry, orchestras);
  const side = beside ? 'Mở cả trang' : 'Thu về ngăn bên';
  return (
    <section
      ref={root}
      className="cv-desk"
      data-beside={beside}
      style={look && ({ '--face-hue': look.hue } as CSSProperties)}
      aria-label="Bàn trả lời"
      tabIndex={-1}
      onKeyDown={press}
      // Not on the way down: the line above the queue goes, and the press would miss its row.
      onClick={() => desk.release()}
    >
      <header className="cv-desk-top">
        <h1 className={beside ? 'sr-only' : undefined}>Bàn trả lời</h1>
        <span role="status">{waits > 0 && `${waits} chờ bạn`}</span>
        {onBeside && (
          <button type="button" className="cv-x" title={side} aria-label={side} onClick={onBeside}>
            <Icon name={beside ? 'maximize' : 'columns'} />
          </button>
        )}
        <button
          type="button"
          className="cv-x"
          aria-label="Đóng bàn trả lời"
          onClick={props.onClose}
        >
          <Icon name="close" />
        </button>
      </header>
      {trouble && (
        <p className="cv-error" role="alert">
          {trouble}
        </p>
      )}
      <p className="cv-desk-held" role="status">
        {held}
      </p>
      {unsent > 0 && (
        <p className="cv-error" role="alert">
          {unsent} câu chưa gửi được. Câu nào còn trong hàng chờ thì mở ra gửi lại.
        </p>
      )}
      {!entry && !trouble && (
        <p className="cv-desk-none">{loaded ? 'Không còn gì chờ bạn.' : 'Đang mở…'}</p>
      )}
      {entry && (
        <div className="cv-desk-body">
          {entries.length > 1 && (
            <nav aria-label="Hàng chờ">
              {deskGroups(entries).map(({ title, items }) => (
                <section key={title}>
                  <h2 data-later={items[0].later}>{title}</h2>
                  <ul>
                    {items.map((one) => (
                      <li key={one.id}>
                        <button
                          type="button"
                          aria-current={one.id === shown && !checking ? 'true' : undefined}
                          data-asked={one.askedBack !== undefined}
                          style={{ '--face-hue': lookOf(one, orchestras).hue } as CSSProperties}
                          onClick={() => pick(one.id)}
                        >
                          <SessionFace mood="waiting" size="lg" {...lookOf(one, orchestras)} />
                          <b>{namesOf(one)}</b>
                          <span>{titleLine(one)}</span>
                          <small>{one.askedBack ? 'Đang trả lời bạn' : metaOf(one, now)}</small>
                        </button>
                      </li>
                    ))}
                  </ul>
                </section>
              ))}
              {suggested.length > 0 && (
                <button type="button" className="cv-desk-b" onClick={() => setChecking(suggested)}>
                  Theo đề xuất hết ({suggested.length})
                </button>
              )}
            </nav>
          )}
          {checking ? (
            <SuggestedCheck
              answers={checking}
              onSend={() => {
                void desk.sendSuggested(checking);
                setChecking(null);
              }}
              onCancel={() => setChecking(null)}
            />
          ) : (
            <DeskItem
              key={entry.id}
              desk={desk}
              entry={entry}
              draft={drafts[entry.id] ?? EMPTY_DRAFT}
              now={now}
              look={look!}
              onFind={beside ? onFind : undefined}
              plan={
                entry.kind === 'plan' && (
                  <Plan
                    key={entry.planId}
                    desk={desk}
                    entry={entry}
                    orchestras={orchestras}
                    onReasons={onReasons}
                  />
                )
              }
            />
          )}
        </div>
      )}
      {onElsewhere && (
        <button type="button" className="cv-desk-b cv-desk-elsewhere" onClick={onElsewhere}>
          Đến phiên khác đang chờ
        </button>
      )}
    </section>
  );
}
