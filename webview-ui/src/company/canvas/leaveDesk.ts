/** leaveDesk: what opens something the whole-page desk covers, so the canvas has to come first. */

import type { PaletteTarget } from '../commandPalette.js';
import type { ShortcutId } from '../shortcuts.js';

/** These open a window or a page of their own, over the desk or in place of it. */
const STAYS = ['open-roles', 'show-shortcuts', 'open-usage', 'open-git-tree'];

/** Whether what was picked in the search shows beside or on the canvas. */
export const leavesDesk = (target: PaletteTarget): boolean =>
  target.kind !== 'action' || !STAYS.includes(target.action);

/** What a shortcut shows: `open` when it is open already, only out of sight. */
export function keyUnderDesk(
  id: ShortcutId | null,
  shell: { sidebarCollapsed: boolean; opened: { kind: string } | null },
): 'open' | 'opens' | undefined {
  if (id === 'board.sidebar') return shell.sidebarCollapsed ? 'opens' : 'open';
  if (id === 'board.files') return shell.opened?.kind === 'files' ? 'open' : 'opens';
  return undefined;
}
