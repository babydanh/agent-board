/** tidy: what the clean-up window shows of the leftovers. Pure. */

import type { OrchestraLeftover } from '../../../../core/src/orchestra.js';

const UNITS = ['KB', 'MB', 'GB'];

export function sizeText(bytes: number): string {
  let size = bytes / 1024;
  let unit = 0;
  while (size >= 1024 && unit < UNITS.length - 1) {
    size /= 1024;
    unit += 1;
  }
  const shown = Math.max(size, 1).toLocaleString('vi-VN', { maximumFractionDigits: 1 });
  return `${shown} ${UNITS[unit]}`;
}

export const splitLeftovers = (items: readonly OrchestraLeftover[]) => ({
  removable: items.filter((item) => item.state === 'removable'),
  kept: items.filter((item) => item.state !== 'removable'),
});

export function removeLabel(chosen: readonly OrchestraLeftover[]): string {
  if (chosen.length === 0) return 'Dọn';
  const bytes = chosen.reduce((sum, item) => sum + (item.bytes ?? 0), 0);
  return bytes === 0 ? `Dọn ${chosen.length}` : `Dọn ${chosen.length}, trả lại ${sizeText(bytes)}`;
}

export function quietText(minutes: number): string {
  return minutes < 120 ? `để yên ${minutes} phút` : `để yên ${Math.floor(minutes / 60)} giờ`;
}

/** What is unticked in a list read again: what the user unticked, and what was not on screen
 *  before. Only the first list comes ticked. */
export function stillSpared(
  spared: ReadonlySet<string>,
  before: readonly { path: string }[] | undefined,
  items: readonly { path: string }[],
): Set<string> {
  const seen = before && new Set(before.map((item) => item.path));
  const stays = (path: string) => spared.has(path) || (seen !== undefined && !seen.has(path));
  return new Set(items.map((item) => item.path).filter(stays));
}

/** "Nothing to tidy" is only true once git and the machines have both answered. */
export const nothingToTidy = (
  here: readonly unknown[] | undefined,
  elsewhere: readonly unknown[] | undefined,
) => here?.length === 0 && elsewhere?.length === 0;
