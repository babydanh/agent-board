import { describe, expect, it } from 'vitest';

import { richLines } from '../src/company/canvas/richLines.js';

const first = (text: string) => richLines(text)[0];

describe('TC-LOG-01 what is said is told apart by kind', () => {
  it('marks code, what is stressed, links and exit codes', () => {
    expect(first('Sửa `a.ts` **xong**, mã thoát 0').parts).toEqual([
      { text: 'Sửa ' },
      { tone: 'code', text: 'a.ts' },
      { text: ' ' },
      { tone: 'strong', text: 'xong' },
      { text: ', ' },
      { tone: 'good', text: 'mã thoát 0' },
    ]);
    expect(first('exit 1 https://a.vn/x').parts).toEqual([
      { tone: 'bad', text: 'exit 1' },
      { text: ' ' },
      { tone: 'link', text: 'https://a.vn/x' },
    ]);
    expect(first('Có **bản `main` mới**').parts.map((one) => one.tone)).toEqual([
      undefined,
      'strong',
      'code',
      'strong',
    ]);
  });
  it('knows headings, points and the choices it offers', () => {
    expect(first('## Kết quả')).toMatchObject({ kind: 'title', parts: [{ text: 'Kết quả' }] });
    expect(first('**Kết quả**').kind).toBe('title');
    expect(first('  - một ý')).toMatchObject({ kind: 'point', indent: 2, mark: '•' });
    expect(first('2. hai')).toMatchObject({ kind: 'point', mark: '2.' });
    const choice = first('- **A (đề xuất):** sửa luôn');
    expect(choice).toMatchObject({ kind: 'choice', mark: 'A' });
    expect(choice.parts.map((one) => one.text).join('')).toBe('(đề xuất): sửa luôn');
    expect(first('- B: đo trước')).toMatchObject({ kind: 'choice', mark: 'B' });
    const said = (text: string) =>
      first(text)
        .parts.map((one) => one.text)
        .join('');
    expect([said('- B: đo trước'), said('- **B:** đo'), said('- **C. Quét nhóm**')]).toEqual([
      'đo trước',
      'đo',
      'Quét nhóm',
    ]);
    expect(first('- A. Radar')).toMatchObject({ kind: 'choice', mark: 'A' });
    expect(first('A đã xong').kind).toBe('text');
  });
  it('leaves a block of code and a glob as they are written', () => {
    const lines = richLines('```bash\n# **x** - y\n```\nsrc/**/a.ts');
    expect(lines).toEqual([
      { kind: 'code', indent: 0, parts: [{ text: '# **x** - y' }] },
      { kind: 'text', indent: 0, parts: [{ text: 'src/**/a.ts' }] },
    ]);
  });
  it('draws a table without its ruler', () => {
    const lines = richLines('| Lượt | Tổng |\n|---|:--|\n| 1 | `2` |');
    expect(lines.map((one) => one.parts.map((part) => part.text).join(''))).toEqual([
      'Lượt │ Tổng',
      '1 │ 2',
    ]);
  });
});
