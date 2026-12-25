/** Asking the engine who is signed in. */

import type { OrchestraEngineInfo } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';

/** What Settings says beside an engine. */
export function engineWords(engine: OrchestraEngineInfo): string {
  if (engine.note !== undefined) return engine.note;
  if (!engine.installed) return 'chưa cài';
  return engine.signedIn ? 'đã đăng nhập' : (engine.version ?? 'đã cài');
}

type Asker = Pick<OrchestraClient, 'getState' | 'subscribe' | 'request'>;
type Tell = (engines: readonly OrchestraEngineInfo[]) => void;

export function askEngines(client: Asker, tell: Tell): void {
  void client.request('engines.list', {}).then((result) => {
    if (result.ok) tell(result.data.engines);
  });
}

/** Asks each time the line to the engine opens: asked any earlier, the request is never sent. */
export function watchSignIn(client: Asker, tell: Tell): () => void {
  let open = false;
  const look = () => {
    const now = client.getState().connection === 'open';
    if (now && !open) askEngines(client, tell);
    open = now;
  };
  look();
  return client.subscribe(look);
}
