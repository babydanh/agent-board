import type { FormEvent } from 'react';

import type { OrchestraShare } from '../../../../core/src/orchestra.js';

const TIMES = [
  { minutes: 15, label: '15 phút' },
  { minutes: 60, label: '1 giờ' },
  { minutes: 24 * 60, label: '1 ngày' },
  { minutes: 7 * 24 * 60, label: '7 ngày' },
];

const when = (at: number) =>
  new Date(at).toLocaleString('vi-VN', {
    day: '2-digit',
    month: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  });

interface Props {
  /** Absent until the server said. */
  share?: OrchestraShare;
  error: string;
  busy: boolean;
  copied: boolean;
  onStart: (minutes: number) => void;
  onEnd: () => void;
  onCopy: (url: string) => void;
}

function On({ share, busy, copied, onEnd, onCopy }: Props & { share: OrchestraShare }) {
  return (
    <>
      <input
        className="fi"
        readOnly
        aria-label="Link chỉ xem"
        value={share.url}
        onFocus={(event) => event.target.select()}
      />
      <p>
        {share.endsAt !== undefined && `Hết hạn ${when(share.endsAt)} · `}
        {share.viewers} người đang xem
      </p>
      <div className="btns">
        <button type="button" className="b p" onClick={() => onCopy(share.url!)}>
          {copied ? 'Đã chép' : 'Chép link'}
        </button>
        <button type="button" className="b" disabled={busy} onClick={onEnd}>
          Tắt link
        </button>
      </div>
    </>
  );
}

function Off({ busy, onStart }: Props) {
  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    onStart(Number(new FormData(event.currentTarget).get('minutes')));
  };
  return (
    <form onSubmit={submit}>
      <label>
        Hết hạn sau
        <select className="fi" name="minutes" defaultValue={60}>
          {TIMES.map((time) => (
            <option key={time.minutes} value={time.minutes}>
              {time.label}
            </option>
          ))}
        </select>
      </label>
      <button type="submit" className="b p" disabled={busy}>
        Tạo link
      </button>
    </form>
  );
}

export function ShareView(props: Props) {
  const { share, error } = props;
  return (
    <div className="pane">
      <p>
        Ai có link đều xem được nhạc trưởng này, chỉ xem. Mã bí mật được che, nhưng không chắc hết.
      </p>
      <p>Link mở trên máy này, hoặc qua proxy bạn tự đặt.</p>
      {error && (
        <p className="err" role="alert">
          {error}
        </p>
      )}
      {share?.state === 'on' && <On {...props} share={share} />}
      {share?.state === 'off' && <Off {...props} />}
    </div>
  );
}
