/** What the conductors wait on the user for. */

import type { Orchestra, OrchestraAsk } from '../../../../core/src/orchestra.js';

export interface Need {
  orchestraId: string;
  /** Its project, then who waits. */
  who: string;
  ask: OrchestraAsk;
  /** Others who asked the very same thing: one answer goes to all of them. */
  also?: Need[];
}

/** What is never answered for the user: pushing, deploying, merging, deleting, secrets, money, scope. */
const NEVER_FOR_THE_USER =
  /push|deploy|merge|publish|release|delete|remove|drop|reset|force|secret|token|password|\.env|\bmain\b|master|prod|money|pay|buy|scope|đẩy|gộp|xoá|xóa|khoá|khóa|mật khẩu|tiền|phí|mua|phát hành|phạm vi/i;
const SUGGESTED = /\((đề xuất|recommended)\)/i;

/** The choice marked as suggested, when the app may take it for the user. */
export function asSuggested(ask: OrchestraAsk): string | undefined {
  if (ask.kind !== 'question' || ask.multi) return undefined;
  const words = [ask.text, ask.detail ?? '', ...ask.options.map((option) => option.label)];
  if (words.some((text) => NEVER_FOR_THE_USER.test(text))) return undefined;
  return ask.options.find((option) => SUGGESTED.test(option.label))?.value;
}

/** Questions that read the same and offer the same, as one. A permission stays by itself. */
export function sameAsked(needs: readonly Need[]): Need[] {
  const byWords = new Map<string, Need>();
  return needs.flatMap((need) => {
    if (need.ask.kind !== 'question') return [need];
    const key = JSON.stringify([need.ask.text, need.ask.options.map((option) => option.value)]);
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

export function needsYou(conductors: readonly Orchestra[]): Need[] {
  const byId = new Map(conductors.map((one) => [one.id, one]));
  return conductors.flatMap((one) => {
    const project = one.role === 'worker' ? byId.get(one.parent ?? '')?.name : undefined;
    const name = [project, one.name].filter(Boolean).join(' › ');
    const own = one.ask ? [{ orchestraId: one.id, who: name, ask: one.ask }] : [];
    const jobs = one.jobs.flatMap((job) =>
      job.ask ? [{ orchestraId: one.id, who: `${name} › ${job.title}`, ask: job.ask }] : [],
    );
    return [...own, ...jobs];
  });
}
