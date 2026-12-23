import { useEffect } from 'react';

import type { LibraryClaudeRole } from '../../../../core/src/messages.js';
import { AgentFace } from '../components/AgentFace.js';
import { CompanyButton } from '../components/CompanyButton.js';
import { Chip, Empty, Group, Note } from '../components/ui.js';
import { libraryStore } from './libraryClient.js';
import { useLibraryState } from './libraryStore.js';

const GROUPS: {
  source: LibraryClaudeRole['source'];
  title: string;
  warning?: { label: string; detail: string };
}[] = [
  {
    source: 'builtin',
    title: 'Có sẵn',
    warning: {
      label: 'Đổi là ghi đè',
      detail:
        'Đổi model/effort sẽ tạo bản ghi đè trong ~/.claude/agents; bản ghi đè thay lời dặn gốc của Claude cho role đó.',
    },
  },
  { source: 'user', title: 'Role riêng' },
  {
    source: 'plugin',
    title: 'Plugin',
    warning: {
      label: 'Chỉ bật/tắt',
      detail:
        'Role của plugin chỉ bật/tắt được: plugin cập nhật sẽ ghi đè file, nên Board không sửa model/effort của chúng.',
    },
  },
];
const SCOPE_DETAIL =
  'Thay đổi ở đây ghi thẳng vào ~/.claude/agents (model, effort) và ~/.claude/settings.json (bật/tắt), nên áp cho mọi phiên Claude Code trên máy, không riêng Board. Phiên đang mở nhận cài đặt mới khi mở lại.';
const MODELS = ['inherit', 'opus', 'sonnet', 'haiku', 'fable'];
const EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'];

function RoleRow({ role, saving }: { role: LibraryClaudeRole; saving: boolean }) {
  return (
    <tr className="align-middle hover:bg-raised">
      <th scope="row" className="max-w-56 rounded-l-xl px-2 py-1.5 text-left">
        <span className="flex min-w-0 items-center gap-2">
          <AgentFace id={role.name} tone={role.enabled ? 'idle' : 'parked'} />
          <span className="ui-name" title={role.name}>
            {role.name}
          </span>
          {role.overridden && <Chip>đã ghi đè</Chip>}
        </span>
        {role.source === 'builtin' && role.overridden && (
          <CompanyButton
            type="button"
            size="sm"
            disabled={saving}
            aria-label={`Dùng bản gốc cho ${role.name}`}
            onClick={() => libraryStore.setClaudeRole(role.name, { reset: true })}
          >
            Dùng bản gốc
          </CompanyButton>
        )}
      </th>
      <td className="max-w-72 px-2 py-1.5">
        <span className="ui-meta block" title={role.description}>
          {role.description || 'Chưa có mô tả.'}
        </span>
      </td>
      <td className="px-2 py-1.5 text-xs text-text-secondary">
        {role.editable ? (
          <select
            aria-label={`Model của ${role.name}`}
            className="ui-input"
            value={role.model}
            disabled={saving}
            onChange={(event) =>
              libraryStore.setClaudeRole(role.name, { model: event.currentTarget.value })
            }
          >
            {MODELS.map((model) => (
              <option key={model} value={model}>
                {model === 'inherit' ? 'Theo phiên chính' : model}
              </option>
            ))}
            {role.model.startsWith('claude-') && !MODELS.includes(role.model) && (
              <option value={role.model}>{role.model}</option>
            )}
          </select>
        ) : (
          <span>{role.model === 'inherit' ? 'Theo phiên chính' : role.model}</span>
        )}
      </td>
      <td className="px-2 py-1.5 text-xs text-text-secondary">
        {role.editable ? (
          <select
            aria-label={`Effort của ${role.name}`}
            className="ui-input"
            value={role.effort ?? ''}
            disabled={saving}
            onChange={(event) =>
              libraryStore.setClaudeRole(role.name, { effort: event.currentTarget.value || null })
            }
          >
            <option value="">Theo phiên</option>
            {EFFORTS.map((effort) => (
              <option key={effort} value={effort}>
                {effort}
              </option>
            ))}
          </select>
        ) : (
          <span>{role.effort ?? 'Theo phiên'}</span>
        )}
      </td>
      <td className="px-2 py-1.5 text-center text-xs text-text-secondary">
        {role.writesFiles ? 'Có' : 'Không'}
      </td>
      <td className="rounded-r-xl text-center">
        <label className="grid min-h-11 min-w-11 cursor-pointer place-items-center">
          <input
            type="checkbox"
            className="size-4 accent-accent"
            aria-label={`${role.enabled ? 'Tắt' : 'Bật'} ${role.name}`}
            checked={role.enabled}
            disabled={saving}
            onChange={(event) =>
              libraryStore.setClaudeRole(role.name, { enabled: event.currentTarget.checked })
            }
          />
        </label>
      </td>
    </tr>
  );
}

export function ClaudeRolesPage() {
  const state = useLibraryState(libraryStore);
  useEffect(() => {
    libraryStore.requestSnapshot('claudeRoles');
  }, []);
  const roles = state.claudeRoles?.roles ?? [];
  const loading = Object.values(state.pending).some(
    (request) => request.type === 'librarySnapshotRequest' && request.section === 'claudeRoles',
  );
  const saving = Object.values(state.pending).some(
    (request) => request.type === 'libraryClaudeRoleSet',
  );

  return (
    <div className="flex flex-col gap-3">
      {state.errors.claudeRoles && <Note tone="bad">{state.errors.claudeRoles}</Note>}
      {state.errors['command:setClaudeRole'] && (
        <Note tone="bad">{state.errors['command:setClaudeRole']}</Note>
      )}
      <div className="self-start">
        <Chip tone="warn" title={SCOPE_DETAIL}>
          Áp cho mọi phiên Claude Code
        </Chip>
      </div>
      {saving && <Note>Đang lưu thay đổi…</Note>}
      {loading && roles.length === 0 && <Note>Đang quét role Claude…</Note>}
      {!loading && !state.errors.claudeRoles && roles.length === 0 && (
        <Empty title="Chưa có role Claude" />
      )}
      {roles.length > 0 &&
        GROUPS.map((group) => {
          const members = roles.filter((role) => role.source === group.source);
          if (!members.length) return null;
          return (
            <Group
              key={group.source}
              title={group.title}
              {...(group.warning
                ? {
                    actions: <Chip title={group.warning.detail}>{group.warning.label}</Chip>,
                  }
                : {})}
            >
              <div className="overflow-x-auto">
                <table
                  className="w-full min-w-[48rem] border-collapse"
                  aria-description={[group.warning?.detail, SCOPE_DETAIL].filter(Boolean).join(' ')}
                >
                  <thead>
                    <tr className="text-left text-xs text-text-muted">
                      <th className="px-2 py-1 font-medium">Tên</th>
                      <th className="px-2 py-1 font-medium">Mô tả ngắn</th>
                      <th className="px-2 py-1 font-medium">Model</th>
                      <th className="px-2 py-1 font-medium">Effort</th>
                      <th className="px-2 py-1 text-center font-medium">Sửa file</th>
                      <th className="px-2 py-1 text-center font-medium">Bật</th>
                    </tr>
                  </thead>
                  <tbody>
                    {members.map((role) => (
                      <RoleRow key={role.id} role={role} saving={saving} />
                    ))}
                  </tbody>
                </table>
              </div>
            </Group>
          );
        })}
    </div>
  );
}
