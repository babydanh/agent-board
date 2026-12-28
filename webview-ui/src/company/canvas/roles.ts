/** roles: what a terminal on the canvas is, and what it was last asked, in words for the user. */

import type { Orchestra } from '../../../../core/src/orchestra.js';
import type { CanvasFace } from './canvasModel.js';

export const ROLES = {
  head: 'Orchestra tổng',
  lead: 'Orchestra',
  worker: 'Thợ',
  peer: 'Cmd riêng',
};
export type Role = keyof typeof ROLES;

export function roleOf(face: CanvasFace, orchestra: Orchestra): Role {
  if (face.job || orchestra.role === 'worker') return 'worker';
  if (face.peer !== undefined) return 'peer';
  return orchestra.role === 'lead' ? 'head' : 'lead';
}

/** `beside`: who directs in the folder of a session moved in. */
export function whatItIs(role: Role, orchestra: Orchestra, beside = ''): string {
  const folder = orchestra.folder.split(/[\\/]/).filter(Boolean).at(-1) ?? '';
  return {
    head: 'Nhận việc của bạn, giao cho từng dự án',
    lead: `Lo dự án ${folder}, chia việc cho thợ`,
    worker: 'Làm việc mà orchestra ngay trên nó giao',
    peer: `Cmd bạn đưa vào, làm riêng với ${beside}`,
  }[role];
}

/** Said to go on with what was asked before, or written by the program itself. */
const SAYS_NOTHING = /^(chạy|tiếp|làm đi|sao r(ồi)?|<|this session is being continued)/i;
const LEAST = 6;

/** The last thing the user asked that says what it is about. */
export function lastAsked(orchestra: Orchestra): string | undefined {
  return orchestra.chat
    .flatMap((item) => (item.kind === 'user' ? [item.text.replace(/\s+/g, ' ').trim()] : []))
    .filter((text) => text.length >= LEAST && !SAYS_NOTHING.test(text))
    .at(-1);
}

/** A worker with nothing to do: it stays, with what it knows, until it is given work or removed. */
export const atRest = ({ role, state, ask, screen, queued }: Orchestra): boolean =>
  role === 'worker' && state === 'idle' && !ask && !screen && !queued;

/** Its last word is the user's and it is at something: the words are there and wait to be read. */
export function isUnread({ chat, steps, state }: Orchestra): boolean {
  const last = chat.at(-1);
  if (last?.kind !== 'user' || (state !== 'running' && state !== 'asking')) return false;
  return (steps?.at(-1)?.seq ?? 0) < Number(last.id.slice(1));
}
