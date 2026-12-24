import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { UsageDetails } from '../../src/orchestra/usage/UsageDetails.js';

describe('the usage details', () => {
  it('says it is reading only while an answer may still come', () => {
    expect(renderToStaticMarkup(createElement(UsageDetails, {}))).toContain('Đang đọc…');
    expect(renderToStaticMarkup(createElement(UsageDetails, { failed: true }))).not.toContain(
      'Đang đọc',
    );
  });
});
