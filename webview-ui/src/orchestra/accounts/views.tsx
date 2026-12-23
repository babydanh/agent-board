import type { OrchestraAccount } from '../../../../core/src/orchestra.js';

const STATE: Partial<Record<OrchestraAccount['state'], string>> = {
  signed_out: 'chưa đăng nhập',
  limited: 'hết hạn mức',
};

const label = (account: OrchestraAccount) =>
  [account.name, STATE[account.state]].filter(Boolean).join(' · ');

function Trouble({ why }: { why: string }) {
  return (
    <p className="err" role="alert">
      {why}
    </p>
  );
}

interface FieldProps {
  accounts: OrchestraAccount[];
  trouble?: string;
}

export function AccountField({ accounts, trouble }: FieldProps) {
  if (trouble) return <Trouble why={trouble} />;
  if (accounts.length < 2) return null;
  return (
    <label>
      Tài khoản
      <select className="fi" name="account">
        {accounts.map((account) => (
          <option key={account.id} value={account.id}>
            {label(account)}
          </option>
        ))}
      </select>
    </label>
  );
}

interface ListProps extends FieldProps {
  current: string;
  busy: boolean;
  onChoose: (id: string) => void;
}

export function AccountList({ accounts, trouble, current, busy, onChoose }: ListProps) {
  return (
    <>
      {trouble && <Trouble why={trouble} />}
      <div className="btns">
        {accounts.map((account) => (
          <button
            key={account.id}
            type="button"
            className={account.id === current ? 'b p' : 'b'}
            aria-pressed={account.id === current}
            disabled={busy}
            onClick={() => onChoose(account.id)}
          >
            {account.name}
            {STATE[account.state] && <small>{STATE[account.state]}</small>}
          </button>
        ))}
      </div>
    </>
  );
}
