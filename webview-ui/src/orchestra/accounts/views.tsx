import type { OrchestraAccount } from '../../../../core/src/orchestra.js';

const STATE: Partial<Record<OrchestraAccount['state'], string>> = {
  signed_out: 'chưa đăng nhập',
  limited: 'hết hạn mức',
};

const label = (account: OrchestraAccount) =>
  [account.name, STATE[account.state]].filter(Boolean).join(' · ');

export function AccountField({ accounts }: { accounts: OrchestraAccount[] }) {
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

interface ListProps {
  accounts: OrchestraAccount[];
  current: string;
  busy: boolean;
  onChoose: (id: string) => void;
}

export function AccountList({ accounts, current, busy, onChoose }: ListProps) {
  return (
    <div className="btns accounts">
      {accounts.map((account) => (
        <button
          key={account.id}
          type="button"
          className={account.id === current ? 'b p' : 'b'}
          aria-pressed={account.id === current}
          disabled={busy}
          onClick={() => onChoose(account.id)}
        >
          {label(account)}
        </button>
      ))}
    </div>
  );
}
