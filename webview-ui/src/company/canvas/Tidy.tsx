/**
 * Tidy: the clean-up window. The list comes from git each time; only what may go can be chosen,
 * and the server judges it again before removing.
 */

import { type CSSProperties, useCallback, useEffect, useState } from 'react';

import type { OrchestraCloudKept, OrchestraLeftover } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { sessionFaceHue } from '../projects/projectTreeView.js';
import { SessionFace } from '../projects/SessionFace.js';
import { CloudKept } from './CloudKept.js';
import { CrewTidy } from './CrewTidy.js';
import { Dialog } from './Dialog.js';
import { QuietSessions } from './QuietSessions.js';
import { whenOpen } from './signIn.js';
import { nothingToTidy, removeLabel, sizeText, splitLeftovers, stillSpared } from './tidyList.js';

interface Props {
  client: OrchestraClient;
  /** Children still working, which a clean-up never touches. */
  running: number;
  onClose: () => void;
}

interface State {
  /** `undefined` while git is being asked. */
  items?: OrchestraLeftover[];
  /** Paths the user unticked. */
  spared: ReadonlySet<string>;
  busy: boolean;
  message: string;
}

function useTidy(client: OrchestraClient) {
  const [state, setState] = useState<State>({ spared: new Set(), busy: false, message: '' });
  const load = useCallback(
    async (message: string) => {
      const result = await client.request('tidy.list', {});
      setState((now) => ({
        items: result.ok ? result.data.items : now.items,
        // Only what had a box counts as seen: a kept one that may now go comes unticked.
        spared: result.ok
          ? stillSpared(
              now.spared,
              now.items && splitLeftovers(now.items).removable,
              result.data.items,
            )
          : now.spared,
        busy: false,
        message: result.ok ? (result.data.trouble ?? message) : result.message,
      }));
    },
    [client],
  );
  useEffect(() => whenOpen(client, () => void load('')), [client, load]);
  const toggle = (path: string) =>
    setState((now) => {
      const spared = new Set(now.spared);
      if (!spared.delete(path)) spared.add(path);
      return { ...now, spared };
    });
  const remove = async (paths: string[]) => {
    setState((now) => ({ ...now, busy: true, message: '' }));
    const result = await client.request('tidy.remove', { paths });
    if (!result.ok) return load(result.message);
    const { removed, kept } = result.data;
    const stayed = kept.length === 0 ? '' : ` Giữ lại ${kept.length}: ${kept[0].reason}.`;
    await load(`Đã dọn ${removed.length}.${stayed}`);
  };
  return { ...state, toggle, remove, reload: () => load('') };
}

/** Asked again when the line is back, like the lists beside it. */
function useCloudKept(client: OrchestraClient) {
  // `undefined` until the server has answered.
  const [items, setItems] = useState<OrchestraCloudKept[]>();
  const [trouble, setTrouble] = useState('');
  useEffect(
    () =>
      whenOpen(client, () => {
        void client.request('route.kept', {}).then((result) => {
          if (result.ok) setItems(result.data.items);
          setTrouble(result.ok ? '' : `Chưa xem được phần trên cloud: ${result.message}`);
        });
      }),
    [client],
  );
  return { items, trouble };
}

function Row({ item, children }: { item: OrchestraLeftover; children?: React.ReactNode }) {
  return (
    <li
      title={[item.project, item.branch, item.path].filter(Boolean).join('\n')}
      data-kept={children === undefined}
    >
      {children}
      <span
        className="cv-wall-face"
        style={{ '--face-hue': sessionFaceHue(item.path) } as CSSProperties}
      >
        <SessionFace mood="idle" hue={sessionFaceHue(item.path)} />
      </span>
      <span className="cv-left-title">
        <b>{item.title}</b>
        <small>{item.reason}</small>
      </span>
      <span className="cv-left-size">{item.bytes === undefined ? '' : sizeText(item.bytes)}</span>
    </li>
  );
}

export function Tidy({ client, running, onClose }: Props) {
  const { items, spared, busy, message, toggle, remove, reload } = useTidy(client);
  const { removable, kept } = splitLeftovers(items ?? []);
  const chosen = removable.filter((item) => !spared.has(item.path));
  const cloud = useCloudKept(client);
  return (
    <Dialog client={client} title="Dọn phiên cũ" onClose={onClose}>
      {items === undefined && message === '' && <p role="status">Đang xem…</p>}
      {nothingToTidy(items, cloud.items) && message === '' && <p>Không có gì để dọn.</p>}
      {removable.length > 0 && (
        <section>
          <h3>Dọn được</h3>
          <ul className="cv-left">
            {removable.map((item) => (
              <Row key={item.path} item={item}>
                <input
                  type="checkbox"
                  aria-label={`Dọn ${item.title}`}
                  checked={!spared.has(item.path)}
                  onChange={() => toggle(item.path)}
                />
              </Row>
            ))}
          </ul>
        </section>
      )}
      {kept.length > 0 && (
        <section>
          <h3>Giữ lại</h3>
          <ul className="cv-left">
            {kept.map((item) => (
              <Row key={item.path} item={item} />
            ))}
          </ul>
        </section>
      )}
      <CrewTidy client={client} onDone={() => void reload()} />
      <CloudKept items={cloud.items ?? []} />
      {cloud.trouble && <p role="alert">{cloud.trouble}</p>}
      <QuietSessions client={client} />
      <p className="cv-left-note">
        Xoá worktree và nhánh đã gộp. Lịch sử chat vẫn giữ.
        {running > 0 && ` ${running} con đang chạy không bị đụng.`}
      </p>
      <p role="status" className="cv-left-message">
        {message}
      </p>
      <div className="cv-dialog-actions">
        <button
          type="button"
          className="primary"
          disabled={busy || chosen.length === 0}
          onClick={() => void remove(chosen.map((item) => item.path))}
        >
          {removeLabel(chosen)}
        </button>
      </div>
    </Dialog>
  );
}
