import type { OrchestraHit } from '../../../../core/src/orchestra.js';
import { Icon } from '../Icon.js';

const KIND_WORD = { chat: 'Trò chuyện', job: 'Việc', session: 'Phiên', activity: 'Hoạt động' };

const when = (at: number) =>
  new Date(at).toLocaleString('vi-VN', {
    day: '2-digit',
    month: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  });

export interface SearchViewProps {
  query: string;
  /** Absent until something was searched. */
  hits?: OrchestraHit[];
  next?: string;
  error: string;
  onQuery: (query: string) => void;
  onMore: () => void;
  onOpen: (hit: OrchestraHit) => void;
  onRead: (hit: OrchestraHit) => void;
  onClose: () => void;
}

function Hit({ hit, onOpen, onRead }: { hit: OrchestraHit } & SearchViewProps) {
  return (
    <li>
      <div>
        <p>
          <small>{KIND_WORD[hit.kind]}</small> <b>{hit.title}</b>
          {hit.at !== undefined && <small> · {when(hit.at)}</small>}
        </p>
        <p>{hit.snippet}</p>
      </div>
      {hit.id && (
        <button type="button" className="b" onClick={() => onOpen(hit)}>
          Mở
        </button>
      )}
      {hit.hitId && (
        <button type="button" className="b" onClick={() => onRead(hit)}>
          Xem
        </button>
      )}
    </li>
  );
}

/** The input and what was found. */
export function SearchView(props: SearchViewProps) {
  const { query, hits, next, error, onQuery, onMore, onClose } = props;
  return (
    <>
      <header>
        <input
          className="fi"
          type="search"
          aria-label="Tìm trong việc cũ"
          placeholder="Tìm trong việc cũ"
          autoFocus
          autoComplete="off"
          spellCheck={false}
          maxLength={200}
          value={query}
          onChange={(event) => onQuery(event.target.value)}
        />
        <button type="button" className="x" aria-label="Đóng" onClick={onClose}>
          <Icon name="close" />
        </button>
      </header>
      {error && (
        <p className="err" role="alert">
          {error}
        </p>
      )}
      {hits?.length === 0 && <p role="status">Không thấy gì.</p>}
      <ul>
        {hits?.map((hit, i) => (
          <Hit key={i} {...props} hit={hit} />
        ))}
      </ul>
      {next && (
        <button type="button" className="b" onClick={onMore}>
          Thêm
        </button>
      )}
    </>
  );
}
