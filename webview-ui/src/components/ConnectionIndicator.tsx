import { useEffect, useState } from 'react';

import { Chip } from '../company/components/ui.js';
import { transport } from '../transport/index.js';
import type { TransportState } from '../transport/types.js';

const STATE_LABELS: Partial<Record<TransportState, string>> = {
  connecting: 'Đang kết nối…',
  reconnecting: 'Đang kết nối lại…',
  disconnected: 'Mất kết nối',
};

/**
 * Standalone connection status badge. Renders nothing while connected (the happy
 * path, and always in VS Code where the transport is permanently connected), so
 * it is invisible unless the WebSocket drops in standalone mode. It floats over the
 * Board and wears the Board's own chip.
 */
export function ConnectionIndicator() {
  const [state, setState] = useState<TransportState>(transport.state);

  useEffect(() => {
    // Re-read on mount in case the state changed before this subscribed.
    setState(transport.state);
    return transport.onStateChange(setState);
  }, []);

  if (state === 'connected') return null;

  const label = STATE_LABELS[state] ?? 'Mất kết nối';
  return (
    <div
      role="status"
      className="company-ui mobile-safe-top absolute left-1/2 z-20 -translate-x-1/2"
    >
      <Chip tone={state === 'connecting' ? 'warn' : 'bad'}>
        <span
          aria-hidden="true"
          className="company-breathe mr-1.5 inline-block size-2 rounded-full bg-current"
        />
        {label}
      </Chip>
    </div>
  );
}
