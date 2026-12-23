/** What `cloud-giao` calls the repositories it checks out: `/data/home/wt/<repo>-<slug>` or, for all of them, `/data/home/wt/<slug>/<repo>`. */
const TASK_REPOS = ['backend', 'web', 'app'] as const;
const WORKTREE_BASE = '/data/home/wt/';
const HOME_BASE = '/data/home/';

interface LavishFile {
  readonly key: string;
  readonly file: string;
}

/** The first folder of `file` under `base`, or null when the file is not under it. */
function topFolder(file: string, base: string): string | null {
  return file.startsWith(base) ? (file.slice(base.length).split('/')[0] ?? '') : null;
}

/** True when `file` lies under the session's own working folder. A shared base (`/data/home`, `/data/home/wt`) is no session's folder. */
function underCwd(file: string, cwd: string | undefined): boolean {
  const dir = (cwd ?? '').replace(/\/+$/, '');
  if (!dir.startsWith(HOME_BASE) || `${dir}/` === WORKTREE_BASE) return false;
  return file.startsWith(`${dir}/`);
}

/**
 * The machine's Lavish files that belong to one cloud session: whatever lies under the session's own working folder
 * (`cwd`, as the machine reports it), else by name: the worktrees of a `cloud-giao` task (its tmux session is named
 * after the slug), or the checkout `/data/home/<Folder>` of a session started by hand (named after that folder).
 * The name rule alone misses a task on any repository folder, `/data/home/wt/<folder>-<slug>`.
 */
export function lavishOfSession<T extends LavishFile>(
  lavish: readonly T[] | undefined,
  session: string,
  cwd?: string,
): T[] {
  return (lavish ?? []).filter((entry) => {
    if (underCwd(entry.file, cwd)) return true;
    const worktree = topFolder(entry.file, WORKTREE_BASE);
    if (worktree !== null)
      return worktree === session || TASK_REPOS.some((repo) => worktree === `${repo}-${session}`);
    return topFolder(entry.file, HOME_BASE)?.toLowerCase() === session.toLowerCase();
  });
}

/**
 * A blank tab opened inside the click (so it is not blocked as a popup), pointed at Lavish once the port is forwarded.
 * None in the desktop app: its window opens no tabs, and hands the finished address to the user's browser.
 */
export function openPendingTab() {
  if ('isTauri' in window) return null;
  const tab = window.open('about:blank', '_blank');
  if (!tab) return null;
  tab.opener = null;
  tab.document.title = 'Đang nối tới Lavish…';
  tab.document.body.textContent = 'Đang nối cổng tới máy cloud (máy ngủ thì mất 1–2 phút)…';
  return { navigate: (url: string) => tab.location.replace(url), close: () => tab.close() };
}
