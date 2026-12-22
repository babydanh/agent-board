import type { JobState, Orchestra, OrchestraJob } from '../../../core/src/orchestra.js';

export const JOB_WORD: Record<JobState, string> = {
  wait: 'chờ',
  run: 'đang chạy',
  ask: 'chờ bạn',
  done: 'xong',
  failed: 'lỗi',
  stopped: 'đã dừng',
};

export const jobLabel = (state: JobState) =>
  JOB_WORD[state][0].toUpperCase() + JOB_WORD[state].slice(1);

/** Ended without finishing: these say so in words as well as by icon. */
export const isBroken = (state: JobState) => state === 'failed' || state === 'stopped';

export const folderName = (folder: string) =>
  folder
    .split(/[\\/]+/)
    .filter(Boolean)
    .at(-1) ?? folder;

export const askCount = (o: Orchestra) =>
  o.jobs.filter((job) => job.state === 'ask').length + (o.ask ? 1 : 0);

export const runCount = (o: Orchestra) => o.jobs.filter((job) => job.state === 'run').length;

/** One conductor in a few words. */
export function info(o: Orchestra): string {
  if (o.state === 'signed_out') return 'Chưa đăng nhập';
  const asks = askCount(o);
  if (asks) return `${asks} việc chờ bạn`;
  if (o.state === 'error') return 'Có lỗi';
  const running = runCount(o);
  if (running) return `${running} việc đang chạy`;
  if (o.state !== 'idle') return 'Đang làm';
  const finished = o.jobs.length > 0 && o.jobs.every((job) => job.state === 'done');
  return finished ? 'Xong hết' : 'Đang rảnh';
}

/** A job, or without one the conductor's own question. */
export interface BoardCard {
  orchestra: Orchestra;
  job?: OrchestraJob;
}
export interface BoardColumn {
  key: 'wait' | 'run' | 'ask' | 'done';
  title: string;
  cards: BoardCard[];
}

const COLUMNS: { key: BoardColumn['key']; title: string; states: JobState[] }[] = [
  { key: 'wait', title: 'Chờ', states: ['wait'] },
  { key: 'run', title: 'Đang chạy', states: ['run'] },
  { key: 'ask', title: 'Cần bạn', states: ['ask'] },
  { key: 'done', title: 'Xong', states: ['done', 'failed', 'stopped'] },
];

export function boardColumns(orchestras: Orchestra[]): BoardColumn[] {
  return COLUMNS.map(({ key, title, states }) => ({
    key,
    title,
    cards: orchestras.flatMap((orchestra): BoardCard[] => [
      ...(key === 'ask' && orchestra.ask ? [{ orchestra }] : []),
      ...orchestra.jobs
        .filter((job) => states.includes(job.state))
        .map((job) => ({ orchestra, job })),
    ]),
  }));
}
