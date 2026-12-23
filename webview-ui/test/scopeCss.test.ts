import { describe, expect, it } from 'vitest';

import { scopeCss } from '../scopeCss.js';

describe('scopeCss', () => {
  it('keeps every rule inside the scope, the page-wide ones on its root', () => {
    const css = ':root {\n  --bg: red;\n}\nbody {\n  margin: 0;\n}\n.bar b {\n  color: red;\n}\n';
    expect(scopeCss(css, '.ui')).toBe(
      '@scope (.ui) {\n:scope {\n  --bg: red;\n}\n:scope {\n  margin: 0;\n}\n.bar b {\n  color: red;\n}\n}\n',
    );
  });

  it('leaves keyframes outside, where a scope may not hold them', () => {
    const out = scopeCss(
      '@keyframes a {\n  from {\n    top: 0;\n  }\n}\n.b {\n  top: 1px;\n}\n',
      '.ui',
    );
    expect(out.startsWith('@keyframes a {')).toBe(true);
    expect(out.slice(out.indexOf('@scope'))).not.toContain('@keyframes');
  });
});
