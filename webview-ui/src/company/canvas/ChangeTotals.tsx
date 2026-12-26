/**
 * Asks what the jobs changed while the canvas is in sight, and hands the numbers up. The server
 * counts only while somebody asks, so nothing is shown and nothing is counted in a hidden window.
 */

import { useEffect } from 'react';

import type { OrchestraJobTotal } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { ClientContext, useTopic } from '../../orchestra/hooks.js';

function Follow({ onTotals }: { onTotals: (totals: readonly OrchestraJobTotal[]) => void }) {
  const { data } = useTopic('changes.totals', {});
  useEffect(() => {
    if (data) onTotals(data.jobs);
  }, [data, onTotals]);
  return null;
}

export function ChangeTotals({
  client,
  onTotals,
}: {
  client: OrchestraClient;
  onTotals: (totals: readonly OrchestraJobTotal[]) => void;
}) {
  return (
    <ClientContext value={client}>
      <Follow onTotals={onTotals} />
    </ClientContext>
  );
}
