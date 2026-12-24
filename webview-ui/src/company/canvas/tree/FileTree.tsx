/**
 * FileTree: the "Cây" tab of the ledger page. One repository at a time, asked from git when shown;
 * pressing a branch opens its details and every file, pressing a leaf shows that file's diff.
 */

import './tree.css';

import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react';

import type {
  OrchestraGraph,
  OrchestraTreeBranch,
  OrchestraTreeFile,
} from '../../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../../orchestra/client.js';
import { TreeDrawing } from './TreeDrawing.js';
import { type FileTreeRepo, treeRepos } from './treeRepos.js';

interface Props {
  client: OrchestraClient;
  repos: readonly FileTreeRepo[];
  /** Project folders, offered beside the conductors' own. */
  folders: readonly string[];
  sessions: Readonly<Record<string, readonly string[]>>;
  onBranch: (repo: string, worktree: string) => void;
}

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
  const load = useCallback(async () => {
    wanted.current = folder;
    if (!folder) return;
    setRead((now) => (now.folder === folder ? now : {}));
    const result = await client.request('tree.graph', { folder });
    if (wanted.current !== folder) return;
    setRead(result.ok ? { folder, data: result.data } : { folder, problem: result.message });
  }, [client, folder]);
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

function useWidth() {
  const [width, setWidth] = useState(0);
  const ref = useCallback((node: HTMLDivElement | null) => {
    if (!node) return undefined;
    const watch = new ResizeObserver(() => setWidth(node.clientWidth));
    watch.observe(node);
    return () => watch.disconnect();
  }, []);
  return { ref, width };
}

export function FileTree({ client, repos: scanned, folders, sessions, onBranch }: Props) {
  const orchestras = useSyncExternalStore(client.subscribe, () => client.getState().orchestras);
  const repos = treeRepos(scanned, [...folders, ...orchestras.map((one) => one.folder)]);
  const [chosen, setChosen] = useState('');
  const repo = repos.find((one) => one.path === chosen) ?? repos[0];
  const folder = repo?.path ?? '';
  const { data, problem, load } = useGraph(client, folder);
  const { ref, width } = useWidth();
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
  if (!repo) return <p>Chưa có repo nào được quét.</p>;
  return (
    <div ref={ref} className="cv-tree-page">
      <header>
        <select aria-label="Repo" value={folder} onChange={(e) => setChosen(e.target.value)}>
          {repos.map((one) => (
            <option key={one.path} value={one.path}>
              {one.name}
            </option>
          ))}
        </select>
        <button type="button" onClick={() => void load()}>
          Đọc lại cây
        </button>
      </header>
      {open?.folder === folder && <Detail open={open} onFile={openFile} onClose={closeDetail} />}
      {!data && <p role="status">{problem ?? 'Đang đọc git…'}</p>}
      {data && width > 0 && (
        <TreeDrawing
          graph={data}
          width={width}
          sessions={sessions}
          onBranch={openBranch}
          onFile={openFile}
        />
      )}
    </div>
  );
}
