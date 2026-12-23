import { useEffect, useMemo, useState, useSyncExternalStore } from 'react';

import type { Orchestra } from '../../../../core/src/orchestra.js';
import { OrchestraClient } from '../../orchestra/client.js';
import type { PanelTarget } from '../../orchestra/hooks.js';
import { serverToken } from '../../transport/serverToken.js';

/** What the conductors' pane shows: all of them, one of them, or one job. */
export type ConductorTarget = 'all' | PanelTarget;

const NOBODY: readonly Orchestra[] = [];

function socketUrl(): string {
  const url = new URL('/ws/orchestra', window.location.href);
  url.protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  if (serverToken) url.searchParams.set('token', serverToken);
  return url.href;
}

/**
 * The conductors, where the server has them. A plain Board server does not, and there the client
 * would knock for ever, so one socket asks first.
 */
export function useConductors() {
  const client = useMemo(() => new OrchestraClient(() => new WebSocket(socketUrl())), []);
  const [available, setAvailable] = useState(false);
  useEffect(() => {
    const probe = new WebSocket(socketUrl());
    let mounted = true;
    probe.onopen = () => {
      probe.close();
      if (!mounted) return;
      setAvailable(true);
      client.connect();
    };
    return () => {
      mounted = false;
      probe.close();
    };
  }, [client]);
  const state = useSyncExternalStore(client.subscribe, client.getState);
  return { client, available, orchestras: available ? state.orchestras : NOBODY };
}
