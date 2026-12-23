import type { OrchestraUsage } from '../../../../core/src/orchestra.js';

/** The smallest share left among all windows; `undefined` when none is known. */
export function lowestLeft(usage?: OrchestraUsage): number | undefined {
  const windows = usage?.accounts.flatMap((account) => account.windows) ?? [];
  const known = windows.flatMap((window) => window.leftPercent ?? []);
  return known.length ? Math.min(...known) : undefined;
}

export const share = (left?: number) => (left === undefined ? 'không rõ' : `còn ${left}%`);
