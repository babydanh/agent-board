/**
 * Tidy: the clean-up window. The list comes from git each time; only what may go can be chosen,
 * and the server judges it again before removing.
 */

import { useCallback, useEffect, useState } from 'react';

import type { OrchestraLeftover } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { Dialog } from './Dialog.js';
import { removeLabel, sizeText, splitLeftovers } from './tidy.js';

interface Props {
  client: OrchestraClient;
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
      setState({
        items: result.ok ? result.data.items : [],
        spared: new Set(),
        busy: false,
        message: result.ok ? (result.data.trouble ?? message) : result.message,
      });
    },
    [client],
  );
  useEffect(() => void load(''), [load]);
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
  return { ...state, toggle, remove };
}

function Row({ item, children }: { item: OrchestraLeftover; children?: React.ReactNode }) {
  return (
    <li title={item.path}>
      {children}
      <span className="cv-left-title">{item.title}</span>
      <span className="cv-left-size">{item.bytes === undefined ? '' : sizeText(item.bytes)}</span>
      <small>
        {item.project}
        {item.branch ? ` · ${item.branch}` : ''} · {item.reason}
      </small>
    </li>
  );
}

export function Tidy({ client, onClose }: Props) {
  const { items, spared, busy, message, toggle, remove } = useTidy(client);
  const { removable, kept } = splitLeftovers(items ?? []);
  const chosen = removable.filter((item) => !spared.has(item.path));
  return (
    <Dialog client={client} title="Dọn phiên cũ" onClose={onClose}>
      {items === undefined && <p role="status">Đang xem…</p>}
      {items?.length === 0 && message === '' && <p>Không có gì để dọn.</p>}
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
      <p role="status" className="cv-left-message">
        {message}
      </p>
      <div className="cv-dialog-actions">
        <button type="button" onClick={onClose}>
          Đóng
        </button>
        {removable.length > 0 && (
          <button
            type="button"
            className="primary"
            disabled={busy || chosen.length === 0}
            onClick={() => void remove(chosen.map((item) => item.path))}
          >
            {removeLabel(chosen)}
          </button>
        )}
      </div>
    </Dialog>
  );
}
