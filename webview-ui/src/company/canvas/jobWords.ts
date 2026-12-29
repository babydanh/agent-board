/** What is said of a conductor's child, on its card and on the page of all children. Pure. */

import type { Orchestra, OrchestraJob } from '../../../../core/src/orchestra.js';
import { childName } from './childName.js';
import { plain } from './plain.js';

const WORKING = 'Đang làm';
const STOPPED = 'Đã dừng, giữ việc';

/** A failure's words without the name of the error class before them. */
export const reasonOf = (error: string) => error.replace(/^\w*Error:\s*/, '');

/** For whom or what a waiting child waits; nothing for one that does not wait. */
export function waitsFor(
  { id, jobs }: Pick<Orchestra, 'id' | 'jobs'>,
  job: OrchestraJob,
): string | undefined {
  if (job.state !== 'wait') return undefined;
  const before = jobs.find(
    (one) => job.after.includes(one.id) && one.state !== 'done' && one.state !== 'stopped',
  );
  if (before) return `chờ ${childName(id, before.id)}`;
  if (job.waits) return job.waits;
  return job.machine ? `chờ chỗ ở ${job.machine}` : 'chờ lượt';
}

/** One line about where a child stands. */
export function stateWords(job: OrchestraJob, waits: string | undefined): string {
  switch (job.state) {
    case 'run':
      return WORKING;
    case 'stopped':
      return STOPPED;
    case 'wait':
      return waits ?? 'chờ lượt';
    case 'ask':
      // For a permission the command says more than the question does.
      return job.ask ? plain(job.ask.detail ?? job.ask.text) : 'Chờ bạn';
    case 'failed':
      return job.error ? reasonOf(job.error) : 'Lỗi';
    case 'done': {
      const last = job.tail.at(-1);
      return last === undefined ? 'Xong' : plain(last);
    }
  }
}
