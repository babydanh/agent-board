import type {
  OrchestraUsage,
  OrchestraUsageAccount,
  OrchestraUsageWindow,
} from '../../../../core/src/orchestra.js';
import { share } from './left.js';

const resets = (at: number) =>
  new Date(at).toLocaleString('vi-VN', {
    day: '2-digit',
    month: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  });

function Window({ window: w }: { window: OrchestraUsageWindow }) {
  return (
    <li>
      <span>{w.label}</span>
      <b>{share(w.leftPercent)}</b>
      {w.resetsAt !== undefined && <small>đặt lại {resets(w.resetsAt)}</small>}
    </li>
  );
}

function Account({ account: a }: { account: OrchestraUsageAccount }) {
  const word = { ok: '', old: 'số cũ', signed_out: 'chưa đăng nhập', unknown: '' }[a.state];
  return (
    <section>
      <h3>
        {a.provider}
        {a.name && <small> {a.name}</small>}
        {word && <em> {word}</em>}
      </h3>
      {a.windows.length > 0 ? (
        <ul>
          {a.windows.map((w, i) => (
            <Window key={i} window={w} />
          ))}
        </ul>
      ) : (
        a.state !== 'signed_out' && <p>{share()}</p>
      )}
    </section>
  );
}

interface Props {
  usage?: OrchestraUsage;
  /** The answer will not come: the reason is shown beside this. */
  failed?: boolean;
}

export function UsageDetails({ usage, failed }: Props) {
  if (!usage) return failed ? null : <p role="status">Đang đọc…</p>;
  return (
    <>
      {usage.trouble && <p className="err">{usage.trouble}</p>}
      {usage.accounts.map((account, i) => (
        <Account key={i} account={account} />
      ))}
    </>
  );
}
