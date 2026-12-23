import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { OrchestraHit } from '../../../core/src/orchestra.js';
import { FEATURES } from '../../src/orchestra/features.js';
import { PastLines } from '../../src/orchestra/history/PastLines.js';
import { SearchView, type SearchViewProps } from '../../src/orchestra/history/SearchView.js';

const noop = () => {};
const view = (props: Partial<SearchViewProps>) =>
  renderToStaticMarkup(
    createElement(SearchView, {
      query: '',
      error: '',
      onQuery: noop,
      onMore: noop,
      onOpen: noop,
      onRead: noop,
      onClose: noop,
      ...props,
    }),
  );

const chat: OrchestraHit = {
  kind: 'chat',
  title: 'Cáo',
  snippet: 'sửa lưu đội hình <b>',
  id: 'o1',
  hitId: 'c:o1',
};
const activity: OrchestraHit = { kind: 'activity', title: 'omp', snippet: 'đội hình' };

describe('F7 search', () => {
  it('is loaded from the registry', () => {
    expect(FEATURES.history.search).toBeTypeOf('function');
  });

  it('lists what was found as plain text, with only the buttons that work', () => {
    const markup = view({ query: 'đội', hits: [chat, activity] });
    expect(markup).toContain('Trò chuyện');
    expect(markup).toContain('Hoạt động');
    expect(markup).toContain('sửa lưu đội hình &lt;b&gt;');
    expect(markup.match(/>Mở</g)).toHaveLength(1);
    expect(markup.match(/>Xem</g)).toHaveLength(1);
    expect(markup).not.toContain('Thêm');
  });

  it('is closed by the same button as the panel', () => {
    expect(view({})).toMatch(/aria-label="Đóng"[^>]*><svg/);
  });

  it('says when nothing was found, and offers the next page only when there is one', () => {
    expect(view({ query: 'zz', hits: [] })).toContain('Không thấy gì');
    expect(view({ query: '', hits: undefined })).not.toContain('Không thấy gì');
    expect(view({ hits: [chat], next: '30' })).toContain('Thêm');
  });

  it('shows who said each line of a past conversation', () => {
    const markup = renderToStaticMarkup(
      createElement(PastLines, {
        lines: [
          { kind: 'user', text: 'làm đi' },
          { kind: 'text', text: 'xong' },
          { kind: 'tool', text: 'Sửa file' },
        ],
        older: true,
        onOlder: noop,
      }),
    );
    expect(markup).toContain('Cũ hơn');
    expect(markup).toContain('class="me"');
    expect(markup).toContain('class="tool"');
    expect(markup.indexOf('làm đi')).toBeLessThan(markup.indexOf('xong'));
  });
});
