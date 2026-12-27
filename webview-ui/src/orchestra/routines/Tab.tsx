/** Work a project repeats: a script looks first, a model is asked only when it found something. */

import { type FormEvent, useCallback, useEffect, useState } from 'react';

import type { OrchestraRoutine } from '../../../../core/src/orchestra.js';
import type { ConductorProps } from '../features.js';
import { useClient } from '../hooks.js';

type Act = 'run' | 'alone' | 'remove';
/** How often a run is looked at while it goes on. */
const LOOK_MS = 4000;
const WAKES = { commit: 'Khi có commit mới', hour: 'Mỗi giờ' };
const ENDED = { quiet: 'không có gì', done: 'xong', failed: 'hỏng' };

export function RoutineRow({
  routine,
  onAct,
}: {
  routine: OrchestraRoutine;
  onAct: (act: Act) => void;
}) {
  // Removing cannot be undone, so it is asked for twice.
  const [removing, setRemoving] = useState(false);
  const { last, running } = routine;
  return (
    <li>
      <p>
        <b>{routine.name}</b> · {WAKES[routine.on]}
        {last && ` · ${new Date(last.at).toLocaleString('vi-VN')}: ${ENDED[last.ended]}`}
      </p>
      {last?.text && <p className={last.ended === 'failed' ? 'err' : undefined}>{last.text}</p>}
      <label className="alone">
        <input
          type="checkbox"
          checked={routine.alone}
          disabled={!routine.proven && !routine.alone}
          onChange={() => onAct('alone')}
        />
        {routine.proven || routine.alone ? 'Tự chạy' : 'Tự chạy (chạy thử sạch một lần trước)'}
      </label>
      <div className="btns">
        <button type="button" className="b" disabled={running} onClick={() => onAct('run')}>
          {running ? 'Đang chạy' : 'Chạy thử'}
        </button>
        <button
          type="button"
          className="b d"
          onClick={() => (removing ? onAct('remove') : setRemoving(true))}
          onBlur={() => setRemoving(false)}
        >
          {removing ? 'Xoá thật' : 'Xoá'}
        </button>
      </div>
    </li>
  );
}

export default function Tab({ orchestra }: ConductorProps) {
  const client = useClient();
  const [routines, setRoutines] = useState<OrchestraRoutine[]>();
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const owner = orchestra.id;
  const load = useCallback(async () => {
    const result = await client.request('routine.list', {});
    if (result.ok) setRoutines(result.data.routines.filter((one) => one.owner === owner));
    else setError(result.message);
  }, [client, owner]);
  useEffect(() => void load(), [load]);
  const running = routines?.some((one) => one.running) ?? false;
  useEffect(() => {
    if (!running) return;
    const timer = setInterval(() => void load(), LOOK_MS);
    return () => clearInterval(timer);
  }, [running, load]);

  const act = async ({ id, alone }: OrchestraRoutine, what: Act) => {
    const result = await (what === 'alone'
      ? client.request('routine.alone', { id, on: !alone })
      : client.request(`routine.${what}`, { id }));
    setError(result.ok ? '' : result.message);
    await load();
  };
  const add = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const form = event.currentTarget;
    const field = (name: string) => String(new FormData(form).get(name) ?? '').trim();
    setBusy(true);
    const result = await client.request('routine.add', {
      owner,
      name: field('name'),
      on: field('on') === 'hour' ? 'hour' : 'commit',
      script: field('script'),
      words: field('words'),
    });
    setBusy(false);
    setError(result.ok ? '' : result.message);
    if (!result.ok) return;
    form.reset();
    await load();
  };
  return (
    <div className="pane">
      {error && (
        <p className="err" role="alert">
          {error}
        </p>
      )}
      {!routines && !error && <p role="status">Đang đọc…</p>}
      {routines?.length === 0 && <p>Chưa có việc lặp nào.</p>}
      <ul className="routines">
        {routines?.map((one) => (
          <RoutineRow key={one.id} routine={one} onAct={(what) => void act(one, what)} />
        ))}
      </ul>
      <details>
        <summary>Thêm việc lặp</summary>
        <form onSubmit={(event) => void add(event)}>
          <label>
            Tên
            <input className="fi" name="name" maxLength={16} required placeholder="Canh lỗi" />
          </label>
          <label>
            Chạy khi
            <select name="on">
              <option value="commit">{WAKES.commit}</option>
              <option value="hour">{WAKES.hour}</option>
            </select>
          </label>
          <label>
            Lệnh dò (không in gì thì không gọi model)
            <input
              className="fi"
              name="script"
              maxLength={2000}
              required
              placeholder="npm run -s lint"
            />
          </label>
          <label>
            Giao cho thợ
            <textarea
              className="fi"
              name="words"
              rows={3}
              maxLength={4000}
              required
              placeholder="Sửa lỗi vừa thấy"
            />
          </label>
          <button type="submit" className="b p" disabled={busy}>
            Thêm
          </button>
        </form>
      </details>
    </div>
  );
}
