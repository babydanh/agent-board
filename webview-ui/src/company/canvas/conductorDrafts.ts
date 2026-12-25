/** What was typed to each conductor and not sent: the box leaves the page when its panel opens. */
export const drafts = new Map<string, string>();

/** The words leave the box before the answer and come back if they did not go. `show` writes the
 *  draft, also into the box that is on the page. */
export async function sendDraft<Result extends { ok: boolean }>(
  id: string,
  words: string,
  send: (text: string) => Promise<Result>,
  show: (words: string) => void,
): Promise<Result> {
  show('');
  const result = await send(words);
  if (!result.ok && !drafts.get(id)) show(words);
  return result;
}
