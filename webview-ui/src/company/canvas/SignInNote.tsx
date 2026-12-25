/** Said as soon as the page opens: a conductor cannot work while nobody is signed in. */

import { useCallback, useEffect, useState } from 'react';

import type { OrchestraEngineInfo } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';

export function SignInLine({
  engines,
  onAgain,
}: {
  engines: readonly OrchestraEngineInfo[];
  onAgain: () => void;
}) {
  const out = engines.find((engine) => engine.signedOut);
  if (out === undefined) return null;
  return (
    <p className="cv-signin" role="alert">
      <span>
        {out.name}. {out.note}
      </span>
      <button type="button" onClick={onAgain}>
        Thử lại
      </button>
    </p>
  );
}

export function SignInNote({ client }: { client: OrchestraClient }) {
  const [engines, setEngines] = useState<readonly OrchestraEngineInfo[]>([]);
  const ask = useCallback(() => {
    void client.request('engines.list', {}).then((result) => {
      if (result.ok) setEngines(result.data.engines);
    });
  }, [client]);
  useEffect(ask, [ask]);
  return <SignInLine engines={engines} onAgain={ask} />;
}
