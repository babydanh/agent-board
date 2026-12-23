import { useEffect, useMemo, useState } from 'react';

import type { LibraryAccount } from '../../../../core/src/messages.js';
import { AgentFace } from '../components/AgentFace.js';
import { CompanyButton } from '../components/CompanyButton.js';
import {
  Chip,
  Empty,
  Group,
  IconButton,
  Note,
  Page,
  RowWords,
  SearchBox,
} from '../components/ui.js';
import { libraryStore } from './libraryClient.js';
import { useLibraryState } from './libraryStore.js';

const ACCOUNT_LABELS = {
  claude: 'Claude Code',
  agy: 'Antigravity agy',
  omp: 'omp',
} as const;

export function AccountsPage() {
  const [query, setQuery] = useState('');
  const [refreshRequestId, setRefreshRequestId] = useState('');
  const [loginRequestId, setLoginRequestId] = useState('');
  const library = useLibraryState(libraryStore);
  const snapshot = library.accounts;

  useEffect(() => {
    libraryStore.requestSnapshot('accounts');
  }, []);

  const accounts = useMemo(() => snapshot?.accounts ?? [], [snapshot]);
  const visibleAccounts = useMemo(() => {
    const normalizedQuery = query.trim().toLocaleLowerCase();
    if (normalizedQuery.length === 0) return accounts;
    return accounts.filter((account) => {
      const searchable = [
        ACCOUNT_LABELS[account.tool],
        account.subscriptionType,
        account.orgName,
        account.email,
        account.reason,
        ...(account.providers ?? []),
      ]
        .join(' ')
        .toLocaleLowerCase();
      return searchable.includes(normalizedQuery);
    });
  }, [accounts, query]);

  const loading = Object.values(library.pending).some(
    (request) => request.type === 'librarySnapshotRequest' && request.section === 'accounts',
  );

  const loginResult = loginRequestId === '' ? undefined : library.commandResults[loginRequestId];

  const credentials = accounts.find((account) => account.tool === 'omp')?.credentials ?? [];
  const loginBusy = loginResult === undefined && library.pending[loginRequestId] !== undefined;

  return (
    <Page
      title="Tài khoản"
      actions={
        <>
          <SearchBox label="Tìm tài khoản" value={query} onValue={setQuery} />
          <IconButton
            icon="refresh"
            label={loading ? 'Đang làm mới…' : 'Làm mới'}
            className={loading ? 'animate-spin' : ''}
            disabled={loading}
            onClick={() => setRefreshRequestId(libraryStore.requestSnapshot('accounts', true))}
          />
        </>
      }
    >
      {refreshRequestId !== '' && library.pending[refreshRequestId] === undefined && (
        <Note tone="good">Đã cập nhật trạng thái tài khoản.</Note>
      )}
      {loginResult !== undefined && (
        <Note tone={loginResult.ok ? 'good' : 'bad'}>
          {loginResult.ok
            ? 'Đã mở cửa sổ đăng nhập.'
            : (loginResult.reason ?? 'Không thể mở cửa sổ đăng nhập.')}
        </Note>
      )}
      {library.errors.accounts !== undefined && <Note tone="bad">{library.errors.accounts}</Note>}
      {loading && snapshot === null && <Note>Đang đọc trạng thái tài khoản…</Note>}
      {snapshot !== null && visibleAccounts.length > 0 && (
        <>
          <Group label="Công cụ">
            <ul className="ui-list">
              {visibleAccounts.map((account) => (
                <AccountRow key={account.tool} account={account} />
              ))}
            </ul>
          </Group>
          {snapshot.accounts.some((account) => account.tool === 'omp') && (
            <Group title="Nhà cung cấp omp">
              {credentials.length === 0 ? (
                <p className="ui-meta">Chưa có thông tin xác thực omp.</p>
              ) : (
                <ul className="ui-list">
                  {credentials.map((credential) => (
                    <li
                      key={`${credential.provider}:${credential.credentialType}`}
                      className="ui-row flex-wrap [&>.ui-words]:basis-48"
                    >
                      <RowWords
                        name={credential.provider}
                        meta={
                          <span className="break-words whitespace-normal">
                            {[
                              `Loại: ${credential.credentialType}`,
                              `Cập nhật: ${formatDate(credential.updatedAt)}`,
                              ...(credential.disabledCause === undefined
                                ? []
                                : [`Lý do: ${credential.disabledCause}`]),
                            ].join(', ')}
                          </span>
                        }
                      />
                      <span className="ui-trail max-w-full flex-wrap">
                        {credential.disabled && <Chip tone="bad">Đã vô hiệu hóa</Chip>}
                        {credential.blockedUntilMs !== undefined && (
                          <Chip tone="warn">
                            Bị khóa đến {formatDate(credential.blockedUntilMs)}
                          </Chip>
                        )}
                        <IconButton
                          icon="key"
                          label="Đăng nhập lại"
                          disabled={loginBusy}
                          onClick={() =>
                            setLoginRequestId(libraryStore.loginAccount('omp', credential.provider))
                          }
                        />
                      </span>
                    </li>
                  ))}
                </ul>
              )}
            </Group>
          )}
          <div className="flex flex-wrap gap-2">
            {(['claude', 'agy'] as const).map((tool) => (
              <CompanyButton
                key={tool}
                type="button"
                disabled={library.pending[loginRequestId] !== undefined}
                onClick={() => setLoginRequestId(libraryStore.loginAccount(tool))}
              >
                Đăng nhập lại {ACCOUNT_LABELS[tool]}
              </CompanyButton>
            ))}
          </div>
        </>
      )}
      {snapshot !== null && visibleAccounts.length === 0 && (
        <Empty
          title={query.trim() ? 'Không tìm thấy tài khoản phù hợp' : 'Chưa có thông tin tài khoản'}
          {...(query.trim() ? { hint: 'Thử từ khóa khác.' } : {})}
        />
      )}
    </Page>
  );
}

function AccountRow({ account }: { account: LibraryAccount }) {
  const failed = account.reason !== undefined;
  const stateLabel = failed ? 'Lỗi' : account.loggedIn ? 'Đã đăng nhập' : 'Chưa đăng nhập';
  const details = [
    account.subscriptionType === undefined ? '' : `Gói: ${account.subscriptionType}`,
    account.orgName === undefined ? '' : `Tổ chức: ${account.orgName}`,
    account.email === undefined ? '' : `Email: ${account.email}`,
    account.modelCount === undefined ? '' : `Số model: ${account.modelCount}`,
    account.authMethod === undefined ? '' : `Phương thức: ${account.authMethod}`,
  ]
    .filter(Boolean)
    .join(', ');
  return (
    <li className="ui-row flex-wrap [&>.ui-words]:basis-48">
      <RowWords
        lead={
          <AgentFace
            id={account.tool}
            tone={failed ? 'error' : account.loggedIn ? 'idle' : 'parked'}
          />
        }
        name={ACCOUNT_LABELS[account.tool]}
        meta={details && <span className="break-words whitespace-normal">{details}</span>}
      />
      <Chip tone={failed ? 'bad' : account.loggedIn ? 'good' : 'warn'}>{stateLabel}</Chip>
      {failed && <p className="basis-full text-xs break-words text-danger">{account.reason}</p>}
    </li>
  );
}

function formatDate(value: string | number): string {
  const timestamp =
    typeof value === 'number' ? value : /^\d+$/.test(value) ? Number(value) : undefined;
  const date =
    timestamp === undefined
      ? new Date(value)
      : new Date(timestamp < 1_000_000_000_000 ? timestamp * 1000 : timestamp);
  return Number.isNaN(date.getTime()) ? String(value) : date.toLocaleString('vi-VN');
}
