/** Said as soon as the page opens: a conductor cannot work while nobody is signed in. */

import { useEffect, useState } from 'react';

import type { OrchestraEngineInfo } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { askEngines, watchSignIn } from './signIn.js';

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
  useEffect(() => watchSignIn(client, setEngines), [client]);
  return <SignInLine engines={engines} onAgain={() => askEngines(client, setEngines)} />;
}
