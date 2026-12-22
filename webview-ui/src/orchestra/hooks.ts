import { createContext, useContext, useState, useSyncExternalStore } from 'react';

import type { Command, OrchestraClient, OrchestraPageState } from './client.js';

export const ClientContext = createContext<OrchestraClient | null>(null);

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
