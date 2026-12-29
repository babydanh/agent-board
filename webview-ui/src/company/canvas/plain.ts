/** Markdown bold around words; a glob such as src/**\/a.ts is not one. Splitting on it puts the bold
 * words at the odd places. */
export const BOLD = /(?<![/\w])\*\*([^\s/](?:[^*]*?[^\s/])?)\*\*(?![/\w])/g;

/** A live line is read, not rendered: the markdown bold around words goes, a glob stays. */
export const plain = (text: string): string => text.replace(BOLD, '$1');

/** A terminal line with the mark claude puts before what it does; one that starts with a mark of its
 * own keeps it. */
export const bulleted = (line: string): string =>
  /^[\p{L}\p{N}]/u.test(line) ? `● ${line}` : line;
