import { useCallback, useEffect, useRef, useState } from 'react';

import type { Orchestra } from '../../../core/src/orchestra.js';
import { Avatar } from './Avatar.js';
import { Canvas, Overview } from './Canvas.js';
import { LOOKS } from './constants.js';
import { CreateForm } from './CreateForm.js';
import { GoContext, type PanelTarget, useOrchestra } from './hooks.js';
import { Icon } from './Icon.js';
import { Kanban } from './Kanban.js';
import { MessageForm } from './MessageForm.js';
import { Panel } from './Panel.js';
import { hasSlot } from './parts.js';
import { Rail } from './Rail.js';
import { Slot } from './slots.js';
import { TopBar, type ViewKind } from './TopBar.js';

/** The view last used for one conductor, and for all of them. */
function useRememberedView(kind: 'one' | 'all', first: ViewKind) {
  const key = `orchestra.view.${kind}`;
  const [view, setView] = useState<ViewKind>(() => {
    try {
      const saved = localStorage.getItem(key);
      return saved === 'canvas' || saved === 'kanban' ? saved : first;
    } catch {
      return first;
    }
  });
  const choose = (next: ViewKind) => {
    setView(next);
    try {
      localStorage.setItem(key, next);
    } catch {
      // Storage is off: the choice lasts until the window closes.
    }
  };
  return [view, choose] as const;
}

/** The open panel, and the control the keyboard goes back to when it closes. */
function usePanel(orchestras: Orchestra[]) {
  const [target, setTarget] = useState<PanelTarget>();
  const opener = useRef<Element | null>(null);
  const open = useCallback((next: PanelTarget) => {
    opener.current ??= document.activeElement;
    setTarget(next);
  }, []);
  const close = useCallback(() => setTarget(undefined), []);
  /** Closes because the user went elsewhere: the keyboard stays there. */
  const leave = useCallback(() => {
    opener.current = null;
    setTarget(undefined);
  }, []);

  const orchestra = orchestras.find((o) => o.id === target?.id);
  const job = orchestra?.jobs.find((j) => j.id === target?.jobId);
  // A job the server has let go of leaves the panel with its conductor's conversation.
  const shown = orchestra && { orchestra, job };
  const isOpen = shown !== undefined;
  useEffect(() => {
    if (isOpen || !opener.current) return;
    const back = opener.current;
    opener.current = null;
    if (back instanceof HTMLElement && back.isConnected) back.focus({ preventScroll: true });
  }, [isOpen]);
  return { target: isOpen ? target : undefined, shown, open, close, leave };
}

function Connection() {
  const connection = useOrchestra((s) => s.connection);
  const ready = useOrchestra((s) => s.ready);
  if (connection === 'lost') {
    return (
      <p className="net" role="status">
        Mất kết nối, đang nối lại…
      </p>
    );
  }
  if (connection === 'ended' || connection === 'full') {
    return (
      <p className="net soft" role="status">
        {connection === 'full' ? 'Link đã đủ người xem' : 'Link đã tắt'}
      </p>
    );
  }
  if (!ready) {
    return (
      <p className="net soft" role="status">
        Đang kết nối…
      </p>
    );
  }
  return null;
}

export function App() {
  const orchestras = useOrchestra((s) => s.orchestras);
  const ready = useOrchestra((s) => s.ready);
  const readOnly = useOrchestra((s) => s.readOnly);
  const [searching, setSearching] = useState(false);
  const [picked, setPicked] = useState('');
  const [all, setAll] = useState(false);
  const [creating, setCreating] = useState(false);
  /** Ids known before a conductor was created; the one not among them is the new one. */
  const [known, setKnown] = useState<Set<string>>();
  const [oneView, setOneView] = useRememberedView('one', 'canvas');
  const [allView, setAllView] = useRememberedView('all', 'kanban');
  const panel = usePanel(orchestras);
  const { close, leave } = panel;
  const addButton = useRef<HTMLButtonElement>(null);
  const stage = useRef<HTMLElement>(null);

  const current = orchestras.find((o) => o.id === picked) ?? orchestras.at(0);
  const showAll = all && orchestras.length > 0;
  const view = showAll ? allView : oneView;

  const pick = useCallback(
    (id: string) => {
      setPicked(id);
      setAll(false);
      leave();
    },
    [leave],
  );
  const openPanel = panel.open;
  /** For the features: the conductor becomes the current one and its panel opens. */
  const go = useCallback(
    (target: PanelTarget) => {
      setSearching(false);
      setCreating(false);
      pick(target.id);
      openPanel(target);
    },
    [pick, openPanel],
  );
  const endCreate = useCallback(() => {
    setCreating(false);
    addButton.current?.focus();
  }, []);

  useEffect(() => {
    const fresh = known && orchestras.find((o) => !known.has(o.id));
    if (!fresh) return;
    if (showAll || current?.id !== fresh.id) {
      pick(fresh.id);
      return;
    }
    setKnown(undefined);
    stage.current?.querySelector<HTMLInputElement>('.dock input')?.focus();
  }, [known, orchestras, pick, showAll, current?.id]);

  useEffect(() => {
    const keys = (event: KeyboardEvent) => {
      if (event.isComposing) return;
      const search = (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k';
      if (search && !readOnly && hasSlot('search')) {
        event.preventDefault();
        setSearching(true);
      }
      if (event.key !== 'Escape') return;
      if (searching) setSearching(false);
      else if (creating) endCreate();
      else close();
    };
    window.addEventListener('keydown', keys);
    return () => window.removeEventListener('keydown', keys);
  }, [creating, searching, readOnly, endCreate, close]);

  return (
    <GoContext value={go}>
      <div className="app" data-look={(current?.look ?? 0) % LOOKS}>
        <TopBar
          orchestra={showAll ? null : (current ?? null)}
          count={orchestras.length}
          view={view}
          onView={showAll ? setAllView : setOneView}
        />
        <Rail
          orchestras={orchestras}
          current={showAll ? null : (current?.id ?? '')}
          addRef={addButton}
          onPick={pick}
          onAll={() => {
            setAll(true);
            leave();
          }}
          onAdd={readOnly ? undefined : () => setCreating(true)}
        />
        <main className="stage" ref={stage}>
          {current && view === 'kanban' && (
            <Kanban
              orchestras={showAll ? orchestras : [current]}
              all={showAll}
              selected={panel.target}
              onOpen={panel.open}
            />
          )}
          {showAll && view === 'canvas' && <Overview orchestras={orchestras} onPick={pick} />}
          {current && !showAll && view === 'canvas' && (
            <Canvas
              key={current.id}
              orchestra={current}
              selected={panel.target}
              onOpen={panel.open}
            />
          )}
          {showAll && !readOnly && <Slot name="allView" props={{ orchestras }} />}
          {current && (
            <MessageForm
              className="dock"
              hidden={showAll}
              orchestra={current}
              placeholder={`Giao việc cho ${current.name}`}
              before={
                <button
                  type="button"
                  className="sayAv"
                  aria-label={`Xem trò chuyện với ${current.name}`}
                  onClick={() => panel.open({ id: current.id })}
                >
                  <Avatar look={current.look} />
                </button>
              }
            >
              <button type="submit" className="go" aria-label="Giao việc">
                <Icon name="send" />
              </button>
            </MessageForm>
          )}
          {ready && !readOnly && (creating || !current) && (
            <CreateForm
              first={!current}
              onCreated={(before) => {
                setKnown(before);
                setCreating(false);
              }}
              onClose={endCreate}
            />
          )}
          {panel.shown && <Panel {...panel.shown} onOpen={panel.open} onClose={close} />}
          {searching && (
            <Slot
              name="search"
              props={{
                onClose: () => setSearching(false),
                onOpen: go,
              }}
            />
          )}
          <Connection />
        </main>
      </div>
    </GoContext>
  );
}
