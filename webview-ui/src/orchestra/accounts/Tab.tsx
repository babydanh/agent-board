import './accounts.css';

import { useState } from 'react';

import type { ConductorProps } from '../features.js';
import { useClient } from '../hooks.js';
import { useAccounts } from './useAccounts.js';
import { AccountList } from './views.js';

export default function Tab({ orchestra }: ConductorProps) {
  const client = useClient();
  const accounts = useAccounts(orchestra.engine ?? 'claude');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const current = orchestra.account?.id ?? 'standard';
  const choose = async (id: string) => {
    if (id === current) return;
    setBusy(true);
    const params = { id: orchestra.id, account: id };
    const result = await client.request('accounts.choose', params);
    setError(result.ok ? undefined : result.message);
    setBusy(false);
  };
  return (
    <div className="log">
      {accounts ? (
        <AccountList
          accounts={accounts}
          current={current}
          busy={busy}
          onChoose={(id) => void choose(id)}
        />
      ) : (
        <p role="status">Đang đọc…</p>
      )}
      {accounts && accounts.length > 1 && <p>Đổi tài khoản thì bắt đầu cuộc trò chuyện mới.</p>}
      {error && (
        <p className="err" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
