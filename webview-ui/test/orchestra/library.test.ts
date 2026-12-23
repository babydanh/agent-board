import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraLibraryItem } from '../../../core/src/orchestra.js';
import { FEATURES } from '../../src/orchestra/features.js';
import { CommandList } from '../../src/orchestra/library/CommandList.js';
import { wanted } from '../../src/orchestra/library/wanted.js';

const items: OrchestraLibraryItem[] = [
  {
    itemId: 'project:o1:prompt:fix',
    kind: 'prompt',
    name: 'fix',
    description: 'Sửa lỗi <b>',
    source: 'project',
  },
  { itemId: 'user:skill:ship', kind: 'skill', name: 'ship', description: '', source: 'user' },
];

describe('F9 library', () => {
  it('is loaded from the registry', () => {
    expect(FEATURES.library.messageBox).toBeTypeOf('function');
  });

  it('opens for a command being typed, and for nothing else', () => {
    expect(wanted('/')).toBe('');
    expect(wanted('/vn:re')).toBe('vn:re');
    expect(wanted('/fix this')).toBeNull();
    expect(wanted('a /fix')).toBeNull();
    expect(wanted('')).toBeNull();
  });

  it('lists each command with what it does, as buttons that do not send', () => {
    const markup = renderToStaticMarkup(
      createElement(CommandList, { items, error: '', onPick: () => {} }),
    );
    expect(markup).toContain('/fix');
    expect(markup).toContain('Sửa lỗi &lt;b&gt;');
    expect(markup).toContain('dự án');
    expect(markup.match(/type="button"/g)).toHaveLength(2);
  });

  it('says when there is no such command', () => {
    const empty = createElement(CommandList, { items: [], error: '', onPick: () => {} });
    expect(renderToStaticMarkup(empty)).toContain('Không có lệnh nào');
  });
});
