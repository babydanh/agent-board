/** Keeps a stylesheet to what stands inside `scope`, so two interfaces can share one page. */
export function scopeCss(css: string, scope: string): string {
  const keyframes: string[] = [];
  const rules = css
    // A scope may not hold keyframes; these end at the first brace on a line's start.
    .replace(/^@keyframes [\s\S]*?\n\}\n/gm, (block) => {
      keyframes.push(block);
      return '';
    })
    .replace(/^(:root|body)(?= \{)/gm, ':scope');
  return `${keyframes.join('')}@scope (${scope}) {\n${rules}}\n`;
}
