import { useEffect, useMemo, useState, useSyncExternalStore } from 'react';

import type { Orchestra } from '../../../../core/src/orchestra.js';
import { OrchestraClient } from '../../orchestra/client.js';
import type { PanelTarget } from '../../orchestra/hooks.js';
import { serverToken } from '../../transport/serverToken.js';
import { unplaced } from './tasks.js';

/** What the conductors' pane shows: all of them, one of them, or one job. */
export type ConductorTarget = 'all' | PanelTarget;

/** How often a server that may only be starting is asked again, and the first wait (ms). */
const PROBES = 5;
const PROBE_WAIT_MS = 1000;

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
    let probe: WebSocket;
    let timer = 0;
    const ask = (round: number) => {
      probe = new WebSocket(socketUrl());
      probe.onopen = () => {
        probe.onclose = null;
        probe.close();
        setAvailable(true);
        client.connect();
      };
      probe.onclose = () => {
        if (round < PROBES)
          timer = window.setTimeout(() => ask(round + 1), PROBE_WAIT_MS * 2 ** (round - 1));
      };
    };
    ask(1);
    return () => {
      window.clearTimeout(timer);
      probe.onopen = null;
      probe.onclose = null;
      probe.close();
    };
  }, [client]);
  // Only the list: a line of an open log must not draw the whole frame again.
  const all = useSyncExternalStore(client.subscribe, () => client.getState().orchestras);
  const shown = useMemo(() => unplaced(all), [all]);
  return { client, available, orchestras: available ? shown : NOBODY };
}
