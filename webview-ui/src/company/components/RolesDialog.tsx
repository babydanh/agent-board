/**
 * RolesDialog: the model and thinking level each company role runs on. It opens from the
 * "⋯" menu, the command palette and the sidebar heading. "Đổi" opens the model picker in
 * place under that role; a pick saves through the same command the sidebar used to send,
 * and the server applies it at the role's next turn. Escape closes the dialog.
 */

import { useEffect, useRef, useState } from 'react';

import { COMPANY_HOST_ROLE_BY_ROLE, type CompanyRole } from '../../../../core/src/company.js';
import type { CompanyClient } from '../companyClient.js';
import type { CompanyViewState } from '../companyState.js';
import { COMPANY_ROLES, companyRoleLabel, roleProfile, withRoleModel } from '../roleProfiles.js';
import { matchShortcut } from '../shortcuts.js';
import { AgentFace } from './AgentFace.js';
import { CompanyButton } from './CompanyButton.js';
import { ModelPicker } from './ModelPicker.js';
import { Chip, DialogFrame, Note, RowWords } from './ui.js';

export interface RolesDialogProps {
  client: CompanyClient;
  state: CompanyViewState;
  onClose: () => void;
}

const TITLE_ID = 'roles-dialog-title';

export function RolesDialog({ client, state, onClose }: RolesDialogProps) {
  const [editingRole, setEditingRole] = useState<CompanyRole | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const closeRef = useRef<HTMLButtonElement>(null);

  // Focus the close button on open; on close, return focus to whatever held it before.
  useEffect(() => {
    const returnTo = document.activeElement;
    closeRef.current?.focus();
    return () => {
      if (returnTo instanceof HTMLElement && returnTo.isConnected) returnTo.focus();
    };
  }, []);

  // Escape closes the dialog, through the shortcut registry like the other board sheets.
  useEffect(() => {
    function onKeyDown(event: KeyboardEvent): void {
      if (!matchShortcut('board.escape', event)) return;
      event.preventDefault();
      onClose();
    }
    document.addEventListener('keydown', onKeyDown);
    return () => document.removeEventListener('keydown', onKeyDown);
  }, [onClose]);

  function changeRole(role: CompanyRole, modelId: string, thinking: string | undefined): void {
    const outcome = client.updateRoleProfiles(
      withRoleModel(state.settings?.roleProfiles ?? {}, role, modelId, thinking),
    );
    setEditingRole(null);
    setNotice(
      outcome.ok
        ? `${companyRoleLabel(role)} sẽ dùng ${modelId}${thinking ? ` · ${thinking}` : ''} từ lượt tới.`
        : (outcome.message ?? outcome.errorCode ?? 'Máy chủ từ chối đổi model.'),
    );
  }

  return (
    <DialogFrame
      title="Vai trò & model"
      titleId={TITLE_ID}
      scrimLabel="Đóng vai trò & model"
      closeRef={closeRef}
      width={560}
      onClose={onClose}
    >
      <ul className="ui-list">
        {COMPANY_ROLES.map((role) => {
          const profile = roleProfile(state, role);
          const editing = editingRole === role;
          return (
            <li key={role} className="flex flex-col gap-1.5">
              <div className="ui-row">
                <RowWords
                  lead={<AgentFace id={role} tone="idle" />}
                  name={companyRoleLabel(role)}
                  meta={
                    profile === null ? (
                      'chưa có hồ sơ'
                    ) : (
                      <span className="font-mono">
                        {COMPANY_HOST_ROLE_BY_ROLE[role]} {profile.requestedModel}
                      </span>
                    )
                  }
                />
                <span className="ui-trail">
                  {profile?.thinking ? <Chip title="Mức suy nghĩ">{profile.thinking}</Chip> : null}
                  <CompanyButton
                    size="sm"
                    disabled={profile === null}
                    title={
                      profile === null
                        ? 'Vai này chưa có hồ sơ'
                        : 'Đổi model, hiệu lực từ lượt kế tiếp của vai này'
                    }
                    aria-expanded={editing}
                    aria-label={`Đổi model của ${companyRoleLabel(role)}`}
                    onClick={() => setEditingRole((current) => (current === role ? null : role))}
                  >
                    Đổi
                  </CompanyButton>
                </span>
              </div>
              {editing && profile !== null && (
                <ModelPicker
                  profile={profile}
                  catalog={state.modelCatalog}
                  onPick={(modelId, thinking) => changeRole(role, modelId, thinking)}
                />
              )}
            </li>
          );
        })}
      </ul>
      {notice !== null && <Note testId="role-notice">{notice}</Note>}
    </DialogFrame>
  );
}
