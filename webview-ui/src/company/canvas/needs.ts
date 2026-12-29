/** What the app may answer for the user, what is one question, and the branches that wait. */

import type { Orchestra, OrchestraAsk, OrchestraJob } from '../../../../core/src/orchestra.js';
import type { DeskEntry } from './deskQueue.js';

/** Who waits, and for what. */
export interface Need {
  orchestraId: string;
  who: string;
  ask: OrchestraAsk;
}

/** What is asked, wherever it stands. */
type Asked = Pick<DeskEntry, 'text' | 'detail' | 'options' | 'multi' | 'plain'> & { kind: string };

/** What is never answered for the user: pushing, deploying, merging, deleting, secrets, money, scope. */
const NEVER_FOR_THE_USER =
  /push|deploy|merge|rebase|publish|release|delete|remove|drop|reset|revert|discard|overwrite|force|secret|token|password|api[ _-]?key|\brm\b|truncate|wipe|destroy|paid|cost|subscri|billing|upgrade|\$|gỡ|dọn|bỏ|\.env|\bmain\b|master|prod|money|pay|buy|scope|đẩy|gộp|hợp nhất|triển khai|phát hành|xoá|xóa|huỷ|hủy|ghi đè|khoá|khóa|mật khẩu|tiền|phí|thanh toán|mua|phạm vi/i;
const SUGGESTED = /\((đề xuất|recommended)\)/i;

/** Whether any word the user would read about it names one of those things. */
function risky(ask: Asked): boolean {
  const words = ask.options.flatMap((option) => [option.label, option.hint ?? '']);
  return [ask.text, ask.detail ?? '', ...words].some((text) =>
    NEVER_FOR_THE_USER.test(text.normalize('NFC')),
  );
}

/** The choice marked as suggested, when the app may take it for the user. */
export function asSuggested(ask: Asked): string | undefined {
  // A question not marked as plain stays with the user, whatever its words are.
  if (ask.kind !== 'question' || !ask.plain || ask.multi || risky(ask)) return undefined;
  return ask.options.find((option) => SUGGESTED.test(option.label))?.value;
}

/** Questions that read and explain the same, as one. A permission stays by itself. */
export function sameAsked(entries: readonly DeskEntry[]): DeskEntry[] {
  const byWords = new Map<string, DeskEntry>();
  return entries.flatMap((entry) => {
    const { kind, text, detail, multi, options, later, askedBack } = entry;
    // Each of those is answered one by one.
    if (kind !== 'question' || askedBack || risky(entry)) return [entry];
    const told = options.map((option) => [option.value, option.hint]);
    const key = JSON.stringify([text, detail, multi, told, later === true]);
    const first = byWords.get(key);
    if (first) {
      (first.also ??= []).push(entry);
      return [];
    }
    const own = { ...entry };
    byWords.set(key, own);
    return [own];
  });
}

/** The question whether a job may push these branches. */
export function pushAsk(jobId: string, branch: string): OrchestraAsk {
  return {
    id: `push:${jobId}:${branch}`,
    kind: 'permission',
    text: 'Đẩy nhánh mới lên GitHub?',
    detail: branch,
    options: [],
    multi: false,
  };
}

/** Whether this job, or the one it was handed to, may not push yet: it is asked for once. */
function waitsToPush(conductors: readonly Orchestra[], job: OrchestraJob): boolean {
  if (job.consent === undefined) return false;
  const worker = job.to === undefined ? undefined : conductors.find((one) => one.id === job.to);
  return !worker?.jobs.some((one) => one.consent === job.consent);
}

/** The branches that wait to be pushed. The server's list has none: no program asks for them. */
export function pushesOf(conductors: readonly Orchestra[]): DeskEntry[] {
  return conductors.flatMap((one) => {
    const above = one.role === 'worker' && conductors.find((other) => other.id === one.parent);
    return one.jobs
      .filter((job) => waitsToPush(conductors, job))
      .map((job): DeskEntry => {
        const branch = job.consent!;
        return {
          ...pushAsk(job.id, branch),
          kind: 'permission',
          owner: one.id,
          who: above ? `${one.name} › ${job.title}` : job.title,
          project: above ? above.name : one.name,
          jobId: job.id,
          since: job.startedAt ?? 0,
          options: [
            { value: 'allow', label: 'Cho đẩy' },
            { value: 'stop', label: 'Dừng việc' },
          ],
          push: { jobId: job.id, branch },
        };
      });
  });
}
