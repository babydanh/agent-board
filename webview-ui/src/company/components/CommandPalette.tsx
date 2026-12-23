/**
 * CommandPalette: the quick-find dialog. It ranks the rows it is given as the
 * user types, runs the chosen one, and gives focus back to the control that
 * opened it.
 */

import './ui.css';
import './CommandPalette.css';

import { Fragment, type KeyboardEvent, useEffect, useMemo, useRef, useState } from 'react';

import {
  PALETTE_GROUP_LABELS,
  type PaletteItem,
  type PaletteMatch,
  rankPaletteItems,
} from '../commandPalette.js';
import type { IconName } from '../iconNames.js';
import { AgentFace } from './AgentFace.js';
import { Icon } from './Icon.js';
import { RowWords } from './ui.js';

export interface CommandPaletteProps {
  items: readonly PaletteItem[];
  onRun: (item: PaletteItem) => void;
  onClose: () => void;
}

const LISTBOX_ID = 'palette-listbox';
/** How far PageUp and PageDown move the active row. */
const PAGE_STEP = 5;

function optionId(index: number): string {
  return `palette-opt-${index}`;
}

const GROUP_ICONS: Readonly<Record<'action' | 'task' | 'folder' | 'file', IconName>> = {
  action: 'chevron-right',
  task: 'list',
  folder: 'folder',
  file: 'file-text',
};

/** What leads a row: an agent wears its face, everything else an icon. */
function rowLead({ target }: PaletteItem) {
  if (target.kind === 'session') return <AgentFace id={target.sessionId} tone="idle" />;
  if (target.kind === 'herdr') return <AgentFace id={target.paneId} tone="idle" />;
  if (target.kind === 'sleeping') return <AgentFace id={target.paneId} tone="parked" />;
  return <Icon name={GROUP_ICONS[target.kind]} />;
}

export function CommandPalette({ items, onRun, onClose }: CommandPaletteProps) {
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  // Read during the first render, before autoFocus moves focus into the input.
  const [opener] = useState<Element | null>(() => document.activeElement);

  const matches = useMemo(() => rankPaletteItems(items, query), [items, query]);
  // Clamped at read time, so a shrinking result list never leaves the index past the end.
  const current = matches.length === 0 ? 0 : Math.min(active, matches.length - 1);
  const selected: PaletteMatch | undefined = matches.length === 0 ? undefined : matches[current];

  useEffect(() => {
    // autoFocus covers the first paint. This refocuses after StrictMode's simulated
    // remount, whose restore cleanup below would otherwise leave focus on the opener.
    inputRef.current?.focus();
  }, []);

  useEffect(() => {
    return () => {
      if (opener instanceof HTMLElement) opener.focus();
    };
  }, [opener]);

  useEffect(() => {
    document.getElementById(optionId(current))?.scrollIntoView?.({ block: 'nearest' });
  }, [current]);

  function handleKeyDown(event: KeyboardEvent<HTMLInputElement>): void {
    // While an IME composition is open its keys belong to the IME (Vietnamese Telex).
    if (event.nativeEvent.isComposing) return;
    if (event.key === 'Escape') {
      onClose();
      return;
    }
    if (event.key === 'Enter') {
      if (selected === undefined) return;
      event.preventDefault();
      onRun(selected.item);
      return;
    }
    const count = matches.length;
    if (count === 0) return;
    switch (event.key) {
      case 'ArrowDown':
        event.preventDefault();
        setActive((current + 1) % count);
        return;
      case 'ArrowUp':
        event.preventDefault();
        setActive((current - 1 + count) % count);
        return;
      case 'PageDown':
        event.preventDefault();
        setActive(Math.min(current + PAGE_STEP, count - 1));
        return;
      case 'PageUp':
        event.preventDefault();
        setActive(Math.max(current - PAGE_STEP, 0));
        return;
      default:
        return;
    }
  }

  const emptyText =
    query.trim() === '' ? 'Chưa có mục nào để tìm.' : `Không có kết quả cho “${query.trim()}”.`;

  return (
    <div className="ui-scrim cmdk">
      <button
        type="button"
        aria-label="Đóng tìm nhanh"
        onClick={onClose}
        className="ui-scrim-press"
      />
      <div role="dialog" aria-modal="true" aria-label="Tìm nhanh" className="ui-dialog">
        <span className="ui-search">
          <Icon name="search" />
          <input
            ref={inputRef}
            type="text"
            role="combobox"
            aria-label="Tìm nhanh"
            aria-expanded
            aria-controls={LISTBOX_ID}
            aria-autocomplete="list"
            aria-activedescendant={selected === undefined ? undefined : optionId(current)}
            placeholder="Tìm phiên, agent, việc, thư mục, tệp hoặc lệnh…"
            value={query}
            autoFocus
            onChange={(event) => {
              setQuery(event.target.value);
              setActive(0);
            }}
            onKeyDown={handleKeyDown}
            className="ui-input"
          />
        </span>
        <div
          id={LISTBOX_ID}
          role="listbox"
          aria-label="Kết quả"
          className="min-h-0 flex-1 overflow-y-auto px-1.5 pb-1.5"
        >
          {matches.length === 0 ? (
            <p className="px-3 py-4 text-sm text-text-muted">{emptyText}</p>
          ) : (
            matches.map((match, index) => (
              <Fragment key={match.item.id}>
                {(index === 0 || matches[index - 1].item.group !== match.item.group) && (
                  <div role="presentation" className="ui-meta px-2.5 pt-2.5 pb-1">
                    {PALETTE_GROUP_LABELS[match.item.group]}
                  </div>
                )}
                <div
                  id={optionId(index)}
                  role="option"
                  aria-selected={index === current}
                  data-active={index === current}
                  onClick={() => onRun(match.item)}
                  className="ui-menu-item"
                >
                  <RowWords
                    lead={rowLead(match.item)}
                    name={match.item.title}
                    meta={match.item.subtitle}
                  />
                </div>
              </Fragment>
            ))
          )}
        </div>
        <p className="cmdk-keys">
          <kbd className="ui-key">↑↓</kbd> chọn
          <kbd className="ui-key">Enter</kbd> mở
          <kbd className="ui-key">Esc</kbd> đóng
        </p>
      </div>
    </div>
  );
}
