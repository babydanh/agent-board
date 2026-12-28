/** What the window that moves terminals in shows and does, apart from the page. */

import type { OrchestraOpenSession } from '../../../../core/src/orchestra.js';

const plain = (folder: string) => folder.replaceAll('\\', '/').replace(/\/+$/, '').toLowerCase();

export const lastPart = (folder: string) => folder.split(/[\\/]/).filter(Boolean).at(-1) ?? folder;

/** Those of a project on the board. One with a command running is the user's to choose. */
export function firstTicked(
  items: readonly OrchestraOpenSession[],
  projects: readonly string[],
): Set<string> {
  const known = new Set(projects.map(plain));
  const ours = items.filter((one) => one.state !== 'command' && known.has(plain(one.folder)));
  return new Set(ours.map((one) => one.sessionId));
}

/** A blank tile takes one talk: the first of its folder. */
export function places(items: readonly OrchestraOpenSession[]): string[] {
  const taken = new Set<string>();
  return items.map(({ into }) => {
    if (into === undefined || taken.has(into)) return 'ô riêng';
    taken.add(into);
    return `vào ô ${into}`;
  });
}

const STATES: Record<OrchestraOpenSession['state'], string> = {
  idle: 'Đang rảnh',
  busy: 'Đang làm',
  asks: 'Đang chờ bạn trả lời',
  command: 'Đang rảnh, lệnh đang chạy sẽ tắt',
  unknown: 'Chưa rõ đang làm gì',
};

export const stateText = (one: OrchestraOpenSession, waiting: boolean) =>
  waiting && one.state === 'busy' ? 'Chờ xong lượt' : STATES[one.state];

/** `stop`: the user ticked it knowing that a command runs there. */
export function nextStep(
  one: OrchestraOpenSession | undefined,
  stop: boolean,
): 'move' | 'wait' | 'gone' {
  if (one === undefined) return 'gone';
  return one.state === 'idle' || (one.state === 'command' && stop) ? 'move' : 'wait';
}
