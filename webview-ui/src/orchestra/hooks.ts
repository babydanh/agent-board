import {
  createContext,
  type ReactNode,
  useContext,
  useEffect,
  useState,
  useSyncExternalStore,
} from 'react';

import type { OrchestraTopics } from '../../../core/src/orchestra.js';
import type { Command, OrchestraClient, OrchestraPageState } from './client.js';

export const ClientContext = createContext<OrchestraClient | null>(null);

/** Draws a conductor's face where the page has faces of its own (the Board's canvas). */
export const FaceContext = createContext<((look: number) => ReactNode) | null>(null);

export function useClient(): OrchestraClient {
  const client = useContext(ClientContext);
  if (!client) throw new Error('ClientContext is missing');
  return client;
}

/** `select` must return a part of the state, not a new object. */
export function useOrchestra<T>(select: (state: OrchestraPageState) => T): T {
  const client = useClient();
  const get = () => select(client.getState());
  return useSyncExternalStore(client.subscribe, get, get);
}

/** One control's command: it is closed while the server thinks, and shows why it was refused. */
export function useCommand() {
  const client = useClient();
  const [state, setState] = useState({ busy: false, error: '' });
  const run = async (command: Command): Promise<boolean> => {
    if (state.busy) return false;
    setState({ busy: true, error: '' });
    const result = await client.send(command);
    setState({ busy: false, error: result.ok ? '' : result.message });
    return result.ok;
  };
  return { ...state, run };
}

export type PanelTarget = { id: string; jobId?: string };

/** Shows a conductor, or one of its jobs, from anywhere in the page. */
export const GoContext = createContext<(target: PanelTarget) => void>(() => {});
export const useGo = () => useContext(GoContext);

function watchVisibility(changed: () => void): () => void {
  document.addEventListener('visibilitychange', changed);
  return () => document.removeEventListener('visibilitychange', changed);
}

/**
 * A topic of a feature, open while the component shows it and the window is in sight. `data` stays
 * after closing; `trouble` is why the server ended it; `set` puts in a newer value.
 */
export function useTopic<K extends keyof OrchestraTopics>(
  topic: K,
  params: OrchestraTopics[K]['params'],
  wanted = true,
) {
  type Data = OrchestraTopics[K]['push'];
  const client = useClient();
  const seen = useSyncExternalStore(
    watchVisibility,
    () => !document.hidden,
    () => true,
  );
  const key = `${topic} ${JSON.stringify(params)}`;
  const [state, setState] = useState<{ key: string; data?: Data; trouble?: string }>({ key });
  const open = wanted && seen;
  useEffect(() => {
    if (!open) return;
    return client.open(
      topic,
      params,
      (data) => setState({ key, data }),
      (trouble) => setState((old) => ({ ...old, key, trouble })),
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `key` stands for topic and params
  }, [client, key, open]);
  const set = (data: Data) => setState({ key, data });
  return { ...(state.key === key ? state : { key }), set };
}
