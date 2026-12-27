/** What the conductors wait on the user for. */

import type { Orchestra, OrchestraAsk, OrchestraJob } from '../../../../core/src/orchestra.js';

export interface Need {
  orchestraId: string;
  /** The job that asks; without it, the conductor itself. */
  jobId?: string;
  /** Its project, then who waits. */
  who: string;
  ask: OrchestraAsk;
  /** Not a question of a program: the branches this job may push once the user agrees. */
  push?: { jobId: string; branch: string };
  /** Others who asked the very same thing: one answer goes to all of them. */
  also?: Need[];
}

/** What is never answered for the user: pushing, deploying, merging, deleting, secrets, money, scope. */
const NEVER_FOR_THE_USER =
  /push|deploy|merge|rebase|publish|release|delete|remove|drop|reset|revert|discard|overwrite|force|secret|token|password|api[ _-]?key|\brm\b|truncate|wipe|destroy|paid|cost|subscri|billing|upgrade|\$|gỡ|dọn|bỏ|\.env|\bmain\b|master|prod|money|pay|buy|scope|đẩy|gộp|hợp nhất|triển khai|phát hành|xoá|xóa|huỷ|hủy|ghi đè|khoá|khóa|mật khẩu|tiền|phí|thanh toán|mua|phạm vi/i;
const SUGGESTED = /\((đề xuất|recommended)\)/i;

/** Whether any word the user would read about it names one of those things. */
function risky(ask: OrchestraAsk): boolean {
  const words = ask.options.flatMap((option) => [option.label, option.hint ?? '']);
  return [ask.text, ask.detail ?? '', ...words].some((text) =>
    NEVER_FOR_THE_USER.test(text.normalize('NFC')),
  );
}

/** The choice marked as suggested, when the app may take it for the user. */
export function asSuggested(ask: OrchestraAsk): string | undefined {
  // A question not marked as plain stays with the user, whatever its words are.
  if (ask.kind !== 'question' || !ask.plain || ask.multi || risky(ask)) return undefined;
  return ask.options.find((option) => SUGGESTED.test(option.label))?.value;
}

/** Questions that read and explain the same, as one. A permission stays by itself. */
export function sameAsked(needs: readonly Need[]): Need[] {
  const byWords = new Map<string, Need>();
  return needs.flatMap((need) => {
    const { kind, text, detail, multi, options } = need.ask;
    // Each of those is answered one by one.
    if (kind !== 'question' || risky(need.ask)) return [need];
    const told = options.map((option) => [option.value, option.hint]);
    const key = JSON.stringify([text, detail, multi, told]);
    const first = byWords.get(key);
    if (first) {
      (first.also ??= []).push(need);
      return [];
    }
    const own = { ...need };
    byWords.set(key, own);
    return [own];
  });
}

/** What waits, a project at a time, in the order it came. */
export function byProject(needs: readonly Need[]): { project: string; items: Need[] }[] {
  const groups = new Map<string, Need[]>();
  for (const need of needs) {
    const project = need.who.split(' › ')[0];
    groups.set(project, [...(groups.get(project) ?? []), need]);
  }
  return [...groups].map(([project, items]) => ({ project, items }));
}

/** The job that may not push yet, as a question; one handed on is asked for where it runs. */
function pushOf(conductors: readonly Orchestra[], job: OrchestraJob) {
  const branch = job.consent;
  if (branch === undefined) return undefined;
  const worker = job.to === undefined ? undefined : conductors.find((one) => one.id === job.to);
  if (worker?.jobs.some((one) => one.consent === branch)) return undefined;
  return { ask: pushAsk(job.id, branch), push: { jobId: job.id, branch } };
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

export function needsYou(conductors: readonly Orchestra[]): Need[] {
  const byId = new Map(conductors.map((one) => [one.id, one]));
  return conductors.flatMap((one) => {
    const project = one.role === 'worker' ? byId.get(one.parent ?? '')?.name : undefined;
    const name = [project, one.name].filter(Boolean).join(' › ');
    const own = one.ask ? [{ orchestraId: one.id, who: name, ask: one.ask }] : [];
    const jobs = one.jobs.flatMap((job) => {
      const asked = job.ask ? { ask: job.ask } : pushOf(conductors, job);
      const who = `${name} › ${job.title}`;
      return asked ? [{ orchestraId: one.id, jobId: job.id, who, ...asked }] : [];
    });
    return [...own, ...jobs];
  });
}
