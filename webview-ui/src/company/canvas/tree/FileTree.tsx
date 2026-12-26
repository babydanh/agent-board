/**
 * FileTree: the "Cây" page. One repository at a time, asked from git when shown, over the whole
 * page; pressing a branch opens its details and every file, pressing a leaf shows that file's diff.
 */

import './tree.css';

import {
  type PointerEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type WheelEvent,
} from 'react';

import type {
  OrchestraGraph,
  OrchestraTreeBranch,
  OrchestraTreeFile,
} from '../../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../../orchestra/client.js';
import { Icon } from '../../components/Icon.js';
import { normalizeCheckoutPath } from '../../ledger/ledgerSelection.js';
import { sessionFaceHue } from '../../projects/projectTreeView.js';
import { SessionFace } from '../../projects/SessionFace.js';
import { TreeCanvas } from './TreeCanvas.js';
import {
  fitTree,
  layoutTree,
  noteBaseline,
  type Size,
  type Tree,
  TREE_FILTERS,
  type TreeFilter,
  treeNote,
  type TreeView,
  viewFor,
  zoomed,
} from './treeGeometry.js';
import { type FileTreeRepo, lastWorked, projectFolders, treeRepos } from './treeRepos.js';

interface Props {
  client: OrchestraClient;
  repos: readonly FileTreeRepo[];
  /** Project folders, offered beside the conductors' own. */
  folders: readonly string[];
  sessions: Readonly<Record<string, readonly string[]>>;
  onBranch: (repo: string, worktree: string) => void;
  /** The rest of the page's doors, kept out of the tree's way. */
  menu?: ReactNode;
}

const ZOOM_STEP = 1.2;

interface Read<T> {
  data?: T;
  problem?: string;
}

interface Open {
  branch: OrchestraTreeBranch;
  file?: OrchestraTreeFile;
  diff: Read<{ diff: string; cut: boolean }>;
}

/** The graph of one repository; an answer for the one shown before is dropped. */
function useGraph(client: OrchestraClient, folder: string) {
  const [read, setRead] = useState<Read<OrchestraGraph> & { folder?: string }>({});
  const wanted = useRef(folder);
  // Asked before the link is up, the question is lost: ask again when it opens.
  const connected = useSyncExternalStore(
    client.subscribe,
    () => client.getState().connection === 'open',
  );
  const load = useCallback(async () => {
    wanted.current = folder;
    if (!folder || !connected) return;
    setRead((now) => (now.folder === folder ? now : {}));
    const result = await client.request('tree.graph', { folder });
    if (wanted.current !== folder) return;
    setRead(result.ok ? { folder, data: result.data } : { folder, problem: result.message });
  }, [client, folder, connected]);
  useEffect(() => void load(), [load]);
  return { ...read, load };
}

/** The two header lines name files; they are not changes. */
const lineKind = (line: string) =>
  /^\+(?!\+\+ )/.test(line) ? 'add' : /^-(?!-- )/.test(line) ? 'del' : undefined;

function Detail({
  open,
  onFile,
  onClose,
}: {
  open: Open;
  onFile: (branch: OrchestraTreeBranch, file: OrchestraTreeFile) => void;
  onClose: () => void;
}) {
  const { branch, file, diff } = open;
  const box = useRef<HTMLElement>(null);
  // The pressed button may be inside the box that is drawn anew: the keyboard stays in the box.
  useEffect(() => box.current?.focus({ preventScroll: true }), [branch.name, file?.path]);
  return (
    <section
      ref={box}
      tabIndex={-1}
      className="cv-tree-detail"
      aria-label={file?.path ?? branch.name}
      onKeyDown={(event) => event.key === 'Escape' && onClose()}
    >
      <header>
        <b>{file ? `${branch.name} · ${file.path}` : branch.name}</b>
        <button type="button" aria-label="Đóng diff" onClick={onClose}>
          ×
        </button>
      </header>
      {!file && (
        <ul>
          {branch.files.length === 0 && <li>Không đổi file nào.</li>}
          {branch.files.map((one) => (
            <li key={one.path}>
              <button type="button" onClick={() => onFile(branch, one)}>
                {one.path}
              </button>
            </li>
          ))}
        </ul>
      )}
      {file && !diff.data && <p role="status">{diff.problem ?? 'Đang đọc…'}</p>}
      {diff.data && (
        <pre tabIndex={0}>
          {diff.data.diff.split('\n').map((line, i) => (
            <span key={i} className={lineKind(line)}>
              {line}
              {'\n'}
            </span>
          ))}
          {diff.data.cut && '… (cắt bớt)'}
        </pre>
      )}
    </section>
  );
}

/** The size of the drawing's box, followed. */
function useSize() {
  const [size, setSize] = useState({ width: 0, height: 0 });
  const ref = useCallback((node: HTMLDivElement | null) => {
    if (!node) return undefined;
    const watch = new ResizeObserver(() =>
      setSize({ width: node.clientWidth, height: node.clientHeight }),
    );
    watch.observe(node);
    return () => watch.disconnect();
  }, []);
  return { ref, size };
}

/** What the search and the pressed filter leave lit. */
function useDim(tree: Tree | null) {
  const [words, setWords] = useState('');
  const [filter, setFilter] = useState<TreeFilter['id'] | null>(null);
  const dim = useMemo(() => {
    const picked = TREE_FILTERS.find((one) => one.id === filter);
    const sought = words.trim().toLowerCase();
    const lit = new Set(
      (tree?.limbs ?? [])
        .filter((limb, i, all) => !picked || picked.has(limb, i, all))
        .filter(
          ({ branch }) =>
            !sought ||
            [branch.name, ...branch.files.map((file) => file.path)].some((text) =>
              text.toLowerCase().includes(sought),
            ),
        )
        .map((limb) => limb.branch.name),
    );
    return (branch: OrchestraTreeBranch) => (!!picked || !!sought) && !lit.has(branch.name);
  }, [tree, words, filter]);
  return { words, setWords, filter, setFilter, dim };
}

/** The wheel zooms and a drag moves; the buttons do both without a pointer. */
function useView(tree: Tree | null, size: Size, repo: string) {
  const [moved, setMoved] = useState<{ key: string; view: TreeView } | null>(null);
  const fitted = tree ? fitTree(tree, size) : { x: 0, y: 0, z: 1 };
  const view = viewFor(moved, repo, fitted);
  const held = useRef<{ x: number; y: number } | null>(null);
  const change = (next: (now: TreeView) => TreeView) =>
    tree && setMoved({ key: repo, view: next(view) });
  const zoom = (by: number) => change((now) => ({ ...now, z: zoomed(now.z, by) }));
  const drag = {
    onPointerDown: (event: PointerEvent) => {
      if ((event.target as Element).closest('button, [role="button"]')) return;
      held.current = { x: event.clientX, y: event.clientY };
      event.currentTarget.setPointerCapture(event.pointerId);
    },
    onPointerMove: (event: PointerEvent) => {
      const from = held.current;
      if (!from) return;
      held.current = { x: event.clientX, y: event.clientY };
      change((now) => ({
        ...now,
        x: now.x - (event.clientX - from.x) / now.z,
        y: now.y - (event.clientY - from.y) / now.z,
      }));
    },
    onPointerUp: () => (held.current = null),
    onPointerCancel: () => (held.current = null),
    onWheel: (event: WheelEvent) => zoom(event.deltaY < 0 ? ZOOM_STEP : 1 / ZOOM_STEP),
  };
  return { view, moved: moved?.key === repo, zoom, fit: () => setMoved(null), drag };
}

/** `/` goes to the search box from anywhere that is not a box already. */
function useSlash() {
  const box = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const go = (event: KeyboardEvent) => {
      const at = event.target as Element | null;
      if (event.key !== '/' || at?.closest?.('input, textarea, select')) return;
      event.preventDefault();
      box.current?.focus();
    };
    window.addEventListener('keydown', go);
    return () => window.removeEventListener('keydown', go);
  }, []);
  return box;
}

export function FileTree({ client, repos: scanned, folders, sessions, onBranch, menu }: Props) {
  const orchestras = useSyncExternalStore(client.subscribe, () => client.getState().orchestras);
  // Ages are counted from when the page was opened: in hours, that needs no clock of its own.
  const [now] = useState(() => Date.now());
  const repos = treeRepos(scanned, [...folders, ...projectFolders(orchestras)]);
  const [chosen, setChosen] = useState('');
  const repo = repos.find((one) => one.path === chosen) ?? repos[0];
  const folder = repo?.path ?? '';
  const { data, problem, load } = useGraph(client, folder);
  const { ref, size } = useSize();
  const tree = useMemo(() => (data ? layoutTree(data, sessions) : null), [data, sessions]);
  const { words, setWords, filter, setFilter, dim } = useDim(tree);
  const { view, moved, zoom, fit, drag } = useView(tree, size, folder);
  const search = useSlash();
  /** Counts the readings asked for, so the tree grows again after each. */
  const [grown, setGrown] = useState(0);
  const [open, setOpen] = useState<(Open & { folder: string }) | null>(null);
  const asked = useRef('');
  /** The leaf or branch pressed last, where the keyboard goes back to. */
  const opener = useRef<HTMLElement | null>(null);
  const remember = () => {
    const at = document.activeElement as HTMLElement | null;
    if (at && !at.closest('.cv-tree-detail')) opener.current = at;
  };
  const openFile = async (branch: OrchestraTreeBranch, file: OrchestraTreeFile) => {
    remember();
    const key = `${folder}\n${branch.name}\n${file.path}`;
    asked.current = key;
    setOpen({ folder, branch, file, diff: {} });
    const ask = { folder, branch: branch.name, path: file.path };
    const result = await client.request('tree.diff', ask);
    // A later press wins over a slow answer.
    if (asked.current !== key) return;
    const diff = result.ok ? { data: result.data } : { problem: result.message };
    setOpen({ folder, branch, file, diff });
  };
  const openBranch = (branch: OrchestraTreeBranch) => {
    remember();
    asked.current = '';
    setOpen({ folder, branch, diff: {} });
    if (branch.worktree) onBranch(folder, branch.worktree);
  };
  const closeDetail = () => {
    // An answer still on its way must not open it again.
    asked.current = '';
    setOpen(null);
    opener.current?.focus();
  };
  const reread = () => {
    fit();
    setGrown((n) => n + 1);
    void load();
  };
  if (!repo)
    return (
      <div className="cv-tree-page">
        <div className="cv-tree-corner">{menu}</div>
        <p className="cv-tree-wait">Chưa có repo nào được quét.</p>
      </div>
    );
  return (
    <div className="cv-tree-page">
      <div ref={ref} className="cv-tree-stage" {...drag}>
        {!data && (
          <p role="status" className="cv-tree-wait">
            {problem ?? 'Đang đọc git…'}
          </p>
        )}
        {tree && size.width > 0 && (
          <div key={grown} className="cv-tree-grow">
            <TreeCanvas
              tree={tree}
              size={size}
              view={view}
              dim={dim}
              onBranch={openBranch}
              onFile={openFile}
            />
          </div>
        )}
      </div>
      <div className="cv-tree-repos" role="group" aria-label="Repo">
        {repos.map((one) => (
          <button
            key={one.path}
            type="button"
            title={one.path}
            aria-pressed={one.path === folder}
            onClick={() => setChosen(one.path)}
          >
            {one.name}
          </button>
        ))}
      </div>
      <div className="cv-tree-corner">
        <input
          ref={search}
          type="search"
          aria-label="Tìm nhánh, file"
          placeholder="Tìm nhánh, file  /"
          value={words}
          onChange={(event) => setWords(event.target.value)}
        />
        {menu}
      </div>
      {tree && (
        <div className="cv-tree-filters" role="group" aria-label="Lọc nhánh">
          {orchestras
            .filter((one) => normalizeCheckoutPath(one.folder) === normalizeCheckoutPath(folder))
            .map((one) => (
              <div key={one.id} className="cv-tree-who">
                <SessionFace mood="idle" hue={sessionFaceHue(one.id)} />
                <span>
                  <b>{one.name}</b>
                  <small>
                    {tree.limbs.length} nhánh{lastWorked(one.jobs, now)}
                  </small>
                </span>
                {(one.state === 'running' || one.state === 'asking') && (
                  <i className="cv-tree-live" title="đang chạy" />
                )}
              </div>
            ))}
          {TREE_FILTERS.map((one) => {
            const count = tree.limbs.filter(one.has).length;
            if (count === 0) return null;
            return (
              <button
                key={one.id}
                type="button"
                data-filter={one.id}
                aria-pressed={filter === one.id}
                onClick={() => setFilter(filter === one.id ? null : one.id)}
              >
                {one.label} {count}
              </button>
            );
          })}
        </div>
      )}
      <div className="cv-tree-zoom" role="group" aria-label="Thu phóng" data-held={moved}>
        <button type="button" aria-label="Phóng to" onClick={() => zoom(ZOOM_STEP)}>
          +
        </button>
        <button type="button" aria-label="Vừa khung" onClick={fit}>
          ⛶
        </button>
        <button type="button" aria-label="Thu nhỏ" onClick={() => zoom(1 / ZOOM_STEP)}>
          −
        </button>
        <button type="button" aria-label="Đọc lại cây" onClick={reread}>
          <Icon name="regrow" />
        </button>
      </div>
      <ul className="cv-tree-legend" aria-label="Chú thích">
        <li data-kind="add">thêm</li>
        <li data-kind="mod">sửa</li>
        <li data-kind="del">xoá</li>
        <li data-kind="open">chưa commit</li>
        <li data-kind="house">worktree, sáng đèn là có phiên</li>
      </ul>
      {tree && treeNote(tree) !== '' && (
        <p className="cv-tree-more" style={{ top: noteBaseline(view, size.height) }}>
          {treeNote(tree)}
        </p>
      )}
      {open?.folder === folder && <Detail open={open} onFile={openFile} onClose={closeDetail} />}
    </div>
  );
}
