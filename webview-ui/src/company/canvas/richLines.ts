/** richLines: the light markdown an agent writes, as lines whose parts can be told apart by colour. */

export interface RichPart {
  tone?: 'code' | 'strong' | 'link' | 'good' | 'bad' | 'dim';
  text: string;
}
export interface RichLine {
  /** `choice`: one of the answers it offers, by its letter. */
  kind: 'text' | 'title' | 'point' | 'choice' | 'code' | 'row';
  /** In characters. */
  indent: number;
  /** What stands before it: a dot, a number or the letter of a choice. */
  mark?: string;
  parts: RichPart[];
}

// A glob such as src/**/a.ts is not stressed.
const BOLD = String.raw`(?<![/\w])\*\*([^\s/](?:[^*]*?[^\s/])?)\*\*(?![/\w])`;
const PARTS = new RegExp(
  String.raw`\`([^\`]+)\`|${BOLD}|(https?://[^\s)\`*]+)|((?:mã thoát|exit(?: code)?) (\d+))`,
  'g',
);
const TITLE = new RegExp(String.raw`^(?:#{1,6}\s+(.+)|${BOLD}:?)$`);
const POINT = /^(?:([-*•])|(\d{1,2}\.))\s+(.*)$/;
const CHOICE = /^(\*\*)?([A-D])(?=\s*[:.(*])(.*)$/;
const ROW = /^\|(.+)\|$/;

export function partsOf(text: string): RichPart[] {
  const parts: RichPart[] = [];
  let from = 0;
  for (const found of text.matchAll(PARTS)) {
    const [whole, code, bold, link, exit, value] = found;
    if (found.index > from) parts.push({ text: text.slice(from, found.index) });
    from = found.index + whole.length;
    if (code !== undefined) parts.push({ tone: 'code', text: code });
    else if (bold !== undefined)
      parts.push(...partsOf(bold).map((one) => ({ tone: 'strong' as const, ...one })));
    else if (link !== undefined) parts.push({ tone: 'link', text: link });
    else parts.push({ tone: Number(value) === 0 ? 'good' : 'bad', text: exit });
  }
  if (from < text.length) parts.push({ text: text.slice(from) });
  return parts;
}

function rowOf(cells: string): RichPart[] {
  return cells
    .split('|')
    .flatMap((cell, at) => [
      ...(at > 0 ? [{ tone: 'dim' as const, text: ' │ ' }] : []),
      ...partsOf(cell.trim()),
    ]);
}

function lineOf(line: string): RichLine {
  const said = line.trim();
  const indent = line.length - line.trimStart().length;
  const row = ROW.exec(said);
  if (row) return { kind: 'row', indent, parts: rowOf(row[1]) };
  const title = TITLE.exec(said);
  if (title) return { kind: 'title', indent, parts: partsOf(title[1] ?? title[2]) };
  const point = POINT.exec(said);
  const rest = point ? point[3] : said;
  const choice = CHOICE.exec(rest);
  if (choice) {
    const [, bold = '', mark, after] = choice;
    const said = after.replace(/^\s*[:.]?\s*/, '');
    // The letter alone was stressed: nothing is left of that.
    const parts = partsOf(bold && said.startsWith('**') ? said.slice(2).trimStart() : bold + said);
    return { kind: 'choice', indent, mark, parts };
  }
  if (point) return { kind: 'point', indent, mark: point[2] ?? '•', parts: partsOf(rest) };
  return { kind: 'text', indent, parts: partsOf(said) };
}

export function richLines(text: string): RichLine[] {
  let code = false;
  return text.split('\n').flatMap((line): RichLine[] => {
    if (/^\s*```/.test(line)) {
      code = !code;
      return [];
    }
    if (code) return [{ kind: 'code', indent: 0, parts: [{ text: line }] }];
    return /^\s*\|[-:| ]+\|\s*$/.test(line) ? [] : [lineOf(line)];
  });
}
