/** A live line is read, not rendered: the markdown bold around words goes, a glob stays. */
export const plain = (text: string): string =>
  text.replace(/(?<![/\w])\*\*([^\s/](?:[^*]*?[^\s/])?)\*\*(?![/\w])/g, '$1');
