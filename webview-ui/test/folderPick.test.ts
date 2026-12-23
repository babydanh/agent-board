import { describe, expect, it, vi } from 'vitest';

import { aimAtFolder } from '../src/company/folderPick.js';
import type { FolderFocusInput } from '../src/company/folderView.js';

const folder = (path: string, active: boolean, open: boolean) => ({
  path,
  active,
  open,
  working: 0,
  waiting: 0,
});
const state = (part: Partial<FolderFocusInput>): FolderFocusInput => ({
  viewMode: 'all',
  focusPath: null,
  workspaces: [folder('a', true, true), folder('b', false, true), folder('c', false, false)],
  ...part,
});

function aim(input: FolderFocusInput, path: string): string[] {
  const calls: string[] = [];
  const note = (name: string) => vi.fn((value: string) => void calls.push(`${name} ${value}`));
  const client = {
    openWorkspace: note('open') as never,
    setFocusFolder: note('focus'),
    setViewMode: note('view'),
  };
  aimAtFolder(client, input, path);
  return calls;
}

describe('aimAtFolder', () => {
  it('leaves the one-folder view, where the active folder takes every message', () => {
    expect(aim(state({ viewMode: 'folder', focusPath: 'b' }), 'b')).toEqual([
      'focus b',
      'view all',
    ]);
  });

  it('opens a folder that is not open yet', () => {
    expect(aim(state({}), 'c')).toEqual(['open c', 'view all']);
  });

  it('does nothing when messages go there already', () => {
    expect(aim(state({ focusPath: 'b' }), 'b')).toEqual([]);
  });
});
