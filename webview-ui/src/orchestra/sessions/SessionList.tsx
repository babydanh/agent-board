import type { OrchestraSession } from '../../../../core/src/orchestra.js';
import { folderOf } from './words.js';

const when = (at: number) =>
  new Date(at).toLocaleString('vi-VN', {
    day: '2-digit',
    month: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  });

interface Props {
  sessions: OrchestraSession[];
  onRead: (session: OrchestraSession) => void;
  onTake: (session: OrchestraSession) => void;
}

function Session({ session: s, onRead, onTake }: { session: OrchestraSession } & Props) {
  return (
    <li>
      <div>
        <p>
          <b>{s.title}</b>
        </p>
        <p>
          <small title={s.folder}>
            <span>{folderOf(s.folder)}</span>
            <span>{s.engine === 'omp' ? 'omp' : 'Claude Code'}</span>
            {s.source === 'herdr' && <span>herdr</span>}
            <span>{when(s.updatedAt)}</span>
          </small>
          {s.live && <em> đang chạy</em>}
        </p>
      </div>
      <button type="button" className="b" onClick={() => onRead(s)}>
        Xem
      </button>
      {!s.live && s.engine === 'claude' && (
        <button type="button" className="b" onClick={() => onTake(s)}>
          Tiếp tục
        </button>
      )}
    </li>
  );
}

export function SessionList(props: Props) {
  if (props.sessions.length === 0) return <p role="status">Không có phiên nào.</p>;
  return (
    <ul>
      {props.sessions.map((session) => (
        <Session key={session.sessionId} {...props} session={session} />
      ))}
    </ul>
  );
}
