import { memo } from 'react';

import type {
  OrchestraChangedFile,
  OrchestraChanges,
  OrchestraDiffHunk,
} from '../../../../core/src/orchestra.js';

const WORD: Record<OrchestraChangedFile['state'], string> = {
  added: 'mới',
  modified: 'sửa',
  deleted: 'xoá',
  renamed: 'đổi tên',
};

function FileRow({ file, onPick }: { file: OrchestraChangedFile; onPick: (path: string) => void }) {
  return (
    <li>
      <button type="button" onClick={() => onPick(file.path)}>
        <small>{WORD[file.state]}</small>
        <span>
          {file.from && <s>{file.from}</s>} {file.path}
        </span>
        {file.added !== undefined && <span className="add">+{file.added}</span>}
        {file.removed !== undefined && <span className="del">−{file.removed}</span>}
      </button>
    </li>
  );
}

interface FileListProps {
  changes?: OrchestraChanges;
  onPick: (path: string) => void;
}

export function FileList({ changes, onPick }: FileListProps) {
  if (!changes) return <p role="status">Đang đọc…</p>;
  if (!changes.branch) return <p>Việc này không có worktree riêng.</p>;
  if (changes.files.length === 0) return <p>Chưa đổi tệp nào.</p>;
  return (
    <>
      <ul className="files">
        {changes.files.map((file) => (
          <FileRow key={file.path} file={file} onPick={onPick} />
        ))}
      </ul>
      {changes.truncated && <p>Và còn nữa, không liệt kê hết.</p>}
    </>
  );
}

const Hunk = memo(function Hunk({ hunk }: { hunk: OrchestraDiffHunk }) {
  return (
    <>
      <div className="at">{hunk.header}</div>
      {hunk.lines.map((line, i) => (
        <div key={i} className={line[0] === '+' ? 'add' : line[0] === '-' ? 'del' : undefined}>
          {line}
        </div>
      ))}
    </>
  );
});

interface DiffProps {
  hunks: OrchestraDiffHunk[];
  binary: boolean;
  cut?: boolean;
}

export function Diff({ hunks, binary, cut }: DiffProps) {
  if (binary) return <p>Tệp nhị phân, không xem được.</p>;
  return (
    <>
      <pre className="diff" tabIndex={0}>
        {hunks.map((hunk, i) => (
          <Hunk key={i} hunk={hunk} />
        ))}
      </pre>
      {cut && <p>Thay đổi quá dài, không hiện hết.</p>}
    </>
  );
}
