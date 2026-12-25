import type { Orchestra } from '../../../../core/src/orchestra.js';

interface Props {
  /** `undefined`: every server of the user. */
  tools: Orchestra['tools'];
  /** `undefined` while the names are read. */
  servers?: readonly string[];
  busy: boolean;
  onChoose: (tools: Orchestra['tools']) => void;
}

/** The server names a lean conductor can tick: a ticked one stays even when it is gone. */
export function ToolSet({ tools, servers, busy, onChoose }: Props) {
  const ticked = tools ?? [];
  const names = [...new Set([...(servers ?? []), ...ticked])].sort();
  const tick = (name: string, on: boolean) =>
    onChoose(on ? [...ticked, name] : ticked.filter((one) => one !== name));
  return (
    <fieldset disabled={busy}>
      <legend>Bộ công cụ</legend>
      <label>
        <input type="radio" checked={tools !== undefined} onChange={() => onChoose([])} />
        Gọn: chỉ Board và máy chủ được tích, nhẹ máy
      </label>
      <label>
        <input type="radio" checked={tools === undefined} onChange={() => onChoose(undefined)} />
        Đầy đủ: mọi máy chủ công cụ của bạn
      </label>
      {tools !== undefined && servers === undefined && <p role="status">Đang đọc…</p>}
      {tools !== undefined &&
        names.map((name) => (
          <label key={name} className="tool-server">
            <input
              type="checkbox"
              checked={ticked.includes(name)}
              onChange={(event) => tick(name, event.target.checked)}
            />
            {name}
          </label>
        ))}
    </fieldset>
  );
}
