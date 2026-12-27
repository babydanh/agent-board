/** Where the workers of this one project run; without a choice of its own, as the whole app. */

import { useState } from 'react';

import type { Orchestra } from '../../../../core/src/orchestra.js';
import { useClient } from '../hooks.js';

const CHOICES = [
  ['', 'Như chung'],
  ['home', 'Máy nhà'],
  ['cloud', 'Cloud'],
] as const;

export function WhereRuns({ orchestra }: { orchestra: Orchestra }) {
  const client = useClient();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const now = orchestra.mode ?? '';
  const choose = async (mode: string) => {
    setBusy(true);
    const result = await client.request('route.mode', { id: orchestra.id, mode });
    setBusy(false);
    setError(result.ok ? '' : result.message);
  };
  return (
    <>
      <p>Thợ của {orchestra.name} chạy ở</p>
      <div className="btns" role="group" aria-label="Nơi thợ chạy">
        {CHOICES.map(([mode, words]) => (
          <button
            key={mode}
            type="button"
            className={mode === now ? 'b p' : 'b'}
            aria-pressed={mode === now}
            disabled={busy}
            onClick={() => void choose(mode)}
          >
            {words}
          </button>
        ))}
      </div>
      {error && (
        <p className="err" role="alert">
          {error}
        </p>
      )}
    </>
  );
}
