import { describe, expect, it } from 'vitest';

import { childName } from '../src/company/canvas/childName.js';

describe("a child's name", () => {
  it('stays the same for the same child', () => {
    expect(childName('o1', 'j3')).toBe(childName('o1', 'j3'));
  });

  it('differs between the children of one conductor', () => {
    const names = Array.from({ length: 24 }, (_, at) => childName('o1', `j${at + 1}`));
    expect(new Set(names).size).toBe(24);
  });

  it('is an animal name even for an id without a number', () => {
    expect(childName('o1', 'child')).toMatch(/^\p{Lu}\p{Ll}+ \p{Lu}\p{Ll}+$/u);
  });
});
