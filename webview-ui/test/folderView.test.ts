import { describe, expect, it } from 'vitest';

import type { CompanyWorkspaceEntry } from '../../core/src/messages.js';
import {
  FOLDER_LIST_LOADING_MESSAGE,
  type FolderFocusInput,
  folderListLoading,
  foldersInView,
  inFolderView,
  samePath,
  UNTAGGED_FOLDER,
} from '../src/company/folderView.js';

describe('the folder list while it loads', () => {
  it('is loading until the server has sent a list, even an empty one', () => {
    const list: CompanyWorkspaceEntry[] = [
      { path: 'D:\\du-an', active: true, open: true, working: 0, waiting: 0 },
    ];

    expect(folderListLoading({ workspaces: null })).toBe(true);
    expect(folderListLoading({ workspaces: [] })).toBe(false);
    expect(folderListLoading({ workspaces: list })).toBe(false);
  });

  it('says so in Vietnamese', () => {
    expect(FOLDER_LIST_LOADING_MESSAGE).toBe('Đang tải thư mục…');
  });
});

describe('samePath', () => {
  it('ignores case, the separator and trailing separators', () => {
    expect(
      samePath('D:\\Duancanhan\\Project_QuanLyGiaiDau', 'd:/duancanhan/project_quanlygiaidau/'),
    ).toBe(true);
    expect(samePath('D:\\', 'd:/')).toBe(true);
  });

  it('keeps folders apart when one name starts with the other', () => {
    expect(
      samePath('D:/Duancanhan/Project_QuanLyGiaiDau2', 'D:/Duancanhan/Project_QuanLyGiaiDau'),
    ).toBe(false);
    expect(samePath('V:/Duancanhan/AICheckVAR', 'D:/Duancanhan/AICheckVAR')).toBe(false);
  });
});

describe('inFolderView', () => {
  const ACTIVE = 'D:\\Duancanhan\\Project_QuanLyGiaiDau';
  const OTHER = 'V:\\Duancanhan\\AICheckVAR';
  const folderMode: FolderFocusInput = {
    viewMode: 'folder',
    focusPath: null,
    workspaces: [
      { path: ACTIVE, active: true, open: true, working: 0, waiting: 0 },
      { path: OTHER, active: false, open: true, working: 0, waiting: 0 },
    ],
  };

  it('shows every item in all mode, tagged or not', () => {
    const allMode: FolderFocusInput = { ...folderMode, viewMode: 'all' };
    expect(inFolderView(allMode, OTHER)).toBe(true);
    expect(inFolderView(allMode, undefined)).toBe(true);
  });

  it('shows only the items tagged with the active folder in folder mode', () => {
    expect(inFolderView(folderMode, ACTIVE)).toBe(true);
    expect(inFolderView(folderMode, 'd:/duancanhan/project_quanlygiaidau/')).toBe(true);
    expect(inFolderView(folderMode, OTHER)).toBe(false);
  });

  it('hides an item tagged with no open folder in folder mode', () => {
    expect(inFolderView(folderMode, undefined)).toBe(false);
  });

  it('shows nothing in folder mode when no folder is active', () => {
    const noActive: FolderFocusInput = {
      viewMode: 'folder',
      focusPath: null,
      workspaces: [{ path: OTHER, active: false, open: true, working: 0, waiting: 0 }],
    };
    expect(inFolderView(noActive, OTHER)).toBe(false);
  });

  it('does not match a folder whose name only starts with the active one', () => {
    expect(inFolderView(folderMode, 'D:\\Duancanhan\\Project_QuanLyGiaiDau2')).toBe(false);
  });

  it('shows everything while there is no folder list to filter by', () => {
    const noList: FolderFocusInput = { ...folderMode, workspaces: null };
    expect(inFolderView(noList, undefined)).toBe(true);
    expect(inFolderView(noList, OTHER)).toBe(true);
  });
});

describe('foldersInView', () => {
  const ACTIVE = 'D:\\Duancanhan\\Project_QuanLyGiaiDau';
  const OTHER = 'V:\\Duancanhan\\AICheckVAR';
  const CLOSED = 'E:\\Duancanhan\\Closed';
  // A registry-less host lists its one workspace, active, yet publishes live frames untagged.
  const singleHost: FolderFocusInput = {
    viewMode: 'all',
    focusPath: null,
    workspaces: [{ path: ACTIVE, active: true, open: true, working: 0, waiting: 0 }],
  };
  const registry: FolderFocusInput = {
    viewMode: 'all',
    focusPath: null,
    workspaces: [
      { path: OTHER, active: false, open: true, working: 0, waiting: 0 },
      { path: ACTIVE, active: true, open: true, working: 0, waiting: 0 },
      { path: CLOSED, active: false, open: false, working: 0, waiting: 0 },
    ],
  };

  it('keeps the untagged folder next to the listed one in both modes', () => {
    const keys = [UNTAGGED_FOLDER, ACTIVE];
    expect(foldersInView(singleHost, keys)).toEqual([ACTIVE, UNTAGGED_FOLDER]);
    expect(foldersInView({ ...singleHost, viewMode: 'folder' }, keys)).toEqual([
      ACTIVE,
      UNTAGGED_FOLDER,
    ]);
  });

  it('keeps the untagged folder when it is the only one held', () => {
    expect(foldersInView(singleHost, [UNTAGGED_FOLDER])).toEqual([UNTAGGED_FOLDER]);
    expect(foldersInView({ ...singleHost, viewMode: 'folder' }, [UNTAGGED_FOLDER])).toEqual([
      UNTAGGED_FOLDER,
    ]);
  });

  it('filters tagged folders by the list as before', () => {
    const keys = [CLOSED, ACTIVE, OTHER, 'X:\\Unlisted'];
    expect(foldersInView(registry, keys)).toEqual([OTHER, ACTIVE]);
    expect(foldersInView({ ...registry, viewMode: 'folder' }, keys)).toEqual([ACTIVE]);
    expect(foldersInView({ ...registry, viewMode: 'folder' }, [OTHER])).toEqual([]);
    expect(foldersInView({ ...registry, workspaces: null }, keys)).toEqual(keys);
  });
});
