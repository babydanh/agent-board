/**
 * AssignWorkDialog: gives a piece of work to an agent. The parent sends the command and reads its
 * verdict; this dialog gathers the text, the assignee, the repo, role, code areas and subagent,
 * and, when new work is filed, its schedule: priority, acceptance and the open items it waits
 * for. A fixed assignee is named rather than picked, and a text that may not change is shown
 * read-only (reassigning a work item keeps its text and schedule). Escape closes the dialog;
 * Ctrl/Cmd+Enter submits it.
 */

import {
  type FormEvent,
  type KeyboardEvent as ReactKeyboardEvent,
  useEffect,
  useId,
  useRef,
  useState,
} from 'react';
import { createPortal } from 'react-dom';

import type {
  CompanyRole,
  OmpAgentInfo,
  WorkItem,
  WorkItemAssignee,
} from '../../../../core/src/messages.js';
import {
  priorityLabel,
  WORK_ITEM_ACCEPTANCE_MAX_CHARS,
  WORK_ITEM_DEPENDS_MAX,
  WORK_ITEM_PRIORITY_DEFAULT,
} from '../../../../core/src/workItemGraph.js';
import {
  AGY_OPTION,
  assigneeKeyOf,
  type AssigneeOption,
  AUTO_ASSIGNEE,
  CLAUDE_OPTION,
} from '../assigneeOptions.js';
import type { WorkItemCreateOptions, WorkItemFields } from '../companyMessages.js';
import { companyRoleLabel } from '../roleProfiles.js';
import { openItemsOf, PRIORITY_CHOICES, waitItemLabel } from '../squadView.js';
import {
  AUTO_ASSIGNEE_LABEL,
  normalizeAreas,
  repoShortName,
  WORK_ITEM_AREAS_MAX,
  WORK_ITEM_ROLES,
} from '../workItemView.js';
import { AgentFace } from './AgentFace.js';
import { CompanyButton } from './CompanyButton.js';
import { DialogFrame, Note, RowWords } from './ui.js';

/** What new work carries beyond its assignee and text. */
export interface AssignScheduling {
  /** The folder's open items; the wait list offers them by #n. */
  openItems: readonly WorkItem[];
}

export interface AssignWorkDialogProps {
  title: string;
  submitLabel: string;
  initialText: string;
  /** False when the text is fixed: it is then shown read-only. */
  textEditable: boolean;
  /** When set, the assignee is named rather than picked, and no picker is shown. */
  fixedAssignee?: WorkItemAssignee;
  /** Preselected in the picker when it is among the options. */
  currentAssignee?: WorkItemAssignee;
  options: AssigneeOption[];
  /** The folder's repos, offered as the repo the work runs in; the folder root is the default. */
  repos: readonly string[];
  /** The omp subagents the folder can run, offered in the Subagent field. */
  agents: readonly OmpAgentInfo[];
  /** The repo, role, areas and subagent the work starts with; a reassignment passes the item's. */
  initialFields?: WorkItemFields;
  /**
   * Set when new work is filed: the dialog then offers priority, acceptance and a wait list. A
   * reassignment leaves it unset, so the item keeps its own schedule.
   */
  scheduling?: AssignScheduling;
  /** True while the parent waits for the server's verdict; the submit is then disabled. */
  pending?: boolean;
  /** The reason the last submit was refused, shown in the dialog; null when there is none. */
  notice?: string | null;
  /** Sends the assignee and text, and the schedule when the dialog offered one. */
  onSubmit(assignee: WorkItemAssignee, text: string, options?: WorkItemCreateOptions): void;
  onClose(): void;
}

const NO_AGENT_TEXT = 'Chưa có agent nào trong thư mục này. Mở agent herdr hoặc bấm Phiên mới.';

/** The first picker row: the item goes to whichever agent is free when it runs. */
const AUTO_OPTION: AssigneeOption = {
  key: assigneeKeyOf(AUTO_ASSIGNEE),
  assignee: AUTO_ASSIGNEE,
  label: AUTO_ASSIGNEE_LABEL,
  detail: 'Agent rảnh nhận khi chạy',
  group: 'auto',
};

export function AssignWorkDialog({
  title,
  submitLabel,
  initialText,
  textEditable,
  fixedAssignee,
  currentAssignee,
  options,
  repos,
  agents,
  scheduling,
  initialFields = {},
  pending = false,
  notice = null,
  onSubmit,
  onClose,
}: AssignWorkDialogProps) {
  const [text, setText] = useState(initialText);
  const [selectedKey, setSelectedKey] = useState<string | null>(() =>
    currentAssignee === undefined ? null : assigneeKeyOf(currentAssignee),
  );
  const [priority, setPriority] = useState<number>(WORK_ITEM_PRIORITY_DEFAULT);
  const [acceptance, setAcceptance] = useState('');
  const [waitIds, setWaitIds] = useState<string[]>([]);
  const [repo, setRepo] = useState(initialFields.repo ?? '');
  const [role, setRole] = useState<CompanyRole | ''>(initialFields.role ?? '');
  const [areasText, setAreasText] = useState((initialFields.areas ?? []).join(', '));
  const [agentName, setAgentName] = useState(initialFields.agent ?? '');
  const [opener] = useState<Element | null>(() => document.activeElement);
  const dialogRef = useRef<HTMLDivElement>(null);
  const textRef = useRef<HTMLTextAreaElement>(null);
  const formId = useId();

  const trimmed = text.trim();
  const picked =
    [AUTO_OPTION, CLAUDE_OPTION, AGY_OPTION, ...options].find(
      (option) => option.key === selectedKey,
    ) ?? null;
  const assignee: WorkItemAssignee | null = fixedAssignee ?? picked?.assignee ?? null;
  const waitItems: WorkItem[] = scheduling === undefined ? [] : openItemsOf(scheduling.openItems);
  // Only ids the folder still holds as open items can be waited for; a closed one is dropped.
  const dependsOn = waitIds.filter((id) => waitItems.some((item) => item.id === id));
  const acceptanceText = acceptance.trim();
  const acceptanceTooLong = Array.from(acceptanceText).length > WORK_ITEM_ACCEPTANCE_MAX_CHARS;
  const canSubmit = trimmed !== '' && assignee !== null && !pending && !acceptanceTooLong;
  const areas = normalizeAreas(areasText.split(','));
  const fields: WorkItemFields = {
    repo: repo === '' ? undefined : repo,
    role: role === '' ? undefined : role,
    areas: areas.length === 0 ? undefined : areas,
    agent: agentName === '' ? undefined : agentName,
  };
  const chosenAgent = agents.find((agent) => agent.name === agentName);
  const repoMissing = repo !== '' && !repos.includes(repo);
  const agentMissing = agentName !== '' && chosenAgent === undefined;

  // The text takes the focus when it can change; otherwise the dialog does, so Escape reaches it.
  useEffect(() => {
    if (textEditable) {
      textRef.current?.focus();
    } else {
      dialogRef.current?.focus();
    }
  }, [textEditable]);

  // Focus goes back to the control that opened the dialog.
  useEffect(() => {
    return () => {
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    };
  }, [opener]);

  function submit(): void {
    if (assignee === null || !canSubmit) return;
    if (scheduling === undefined) {
      onSubmit(assignee, trimmed, fields);
      return;
    }
    onSubmit(assignee, trimmed, {
      ...fields,
      priority,
      acceptance: acceptanceText === '' ? undefined : acceptanceText,
      dependsOn,
    });
  }

  function toggleWait(id: string): void {
    setWaitIds((current) => {
      if (current.includes(id)) return current.filter((entry) => entry !== id);
      return current.length >= WORK_ITEM_DEPENDS_MAX ? current : [...current, id];
    });
  }

  function onKeyDown(event: ReactKeyboardEvent<HTMLDivElement>): void {
    if (event.nativeEvent.isComposing) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      onClose();
    } else if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      submit();
    }
  }

  function onFormSubmit(event: FormEvent<HTMLFormElement>): void {
    event.preventDefault();
    submit();
  }

  const herdrRows = options.filter((option) => option.group === 'herdr');
  const sessionRows = options.filter((option) => option.group === 'session');
  const newRows = options.filter((option) => option.group === 'new');
  const groups = [
    { heading: 'Agent herdr', rows: herdrRows },
    { heading: 'Phiên omp', rows: sessionRows },
  ].filter((group) => group.rows.length > 0);
  const hasAgents = herdrRows.length + sessionRows.length > 0;

  const renderRow = (option: AssigneeOption) => {
    const { paneId, sessionId } = option.assignee;
    return (
      <button
        key={option.key}
        type="button"
        aria-pressed={option.key === selectedKey}
        disabled={pending}
        onClick={() => setSelectedKey(option.key)}
        className="ui-row shrink-0 disabled:cursor-default"
      >
        <RowWords
          lead={<AgentFace id={paneId ?? sessionId ?? option.key} tone="idle" />}
          name={option.label}
          meta={option.detail}
        />
      </button>
    );
  };

  const dialog = (
    <div className="company-ui">
      <DialogFrame
        ref={dialogRef}
        title={title}
        titleId="assign-work-title"
        scrimLabel="Đóng hộp thoại giao việc"
        tabIndex={-1}
        onClose={onClose}
        onKeyDown={onKeyDown}
        foot={
          <>
            <CompanyButton type="button" onClick={onClose}>
              Huỷ
            </CompanyButton>
            <CompanyButton type="submit" form={formId} variant="accent" disabled={!canSubmit}>
              {submitLabel}
            </CompanyButton>
          </>
        }
      >
        <form id={formId} onSubmit={onFormSubmit} className="flex flex-col gap-3.5">
          {textEditable ? (
            <label className="ui-field">
              Nội dung việc
              <textarea
                ref={textRef}
                value={text}
                rows={5}
                disabled={pending}
                onChange={(event) => setText(event.target.value)}
                className="ui-input"
              />
            </label>
          ) : (
            <div className="ui-field">
              Nội dung việc
              <p className="ui-code max-h-40 font-sans! text-sm whitespace-pre-wrap break-words text-text!">
                {text}
              </p>
            </div>
          )}
          {fixedAssignee === undefined ? (
            <div className="ui-field">
              <p id="assign-work-picker">Giao cho</p>
              <div
                role="group"
                aria-labelledby="assign-work-picker"
                className="ui-list max-h-64 overflow-y-auto p-0.5"
              >
                {renderRow(AUTO_OPTION)}
                {renderRow(CLAUDE_OPTION)}
                {renderRow(AGY_OPTION)}
                {hasAgents ? null : <p className="px-2 text-text-muted">{NO_AGENT_TEXT}</p>}
                {groups.map((group) => (
                  <div key={group.heading} className="ui-list">
                    <p className="px-2 pt-1">{group.heading}</p>
                    {group.rows.map(renderRow)}
                  </div>
                ))}
                {newRows.map(renderRow)}
              </div>
            </div>
          ) : null}
          <div className="grid gap-3 sm:grid-cols-2">
            <label className="ui-field">
              Repo
              <select
                value={repo}
                disabled={pending}
                onChange={(event) => setRepo(event.target.value)}
                className="ui-input"
              >
                <option value="">Thư mục gốc</option>
                {repos.map((path) => (
                  <option key={path} value={path} title={path}>
                    {repoShortName(path)}
                  </option>
                ))}
                {repoMissing ? (
                  <option value={repo} title={repo}>
                    {repoShortName(repo)} (không còn trong thư mục)
                  </option>
                ) : null}
              </select>
            </label>
            <label className="ui-field">
              Vai
              <select
                value={role}
                disabled={pending}
                onChange={(event) => setRole(event.target.value as CompanyRole | '')}
                className="ui-input"
              >
                <option value="">Không chọn</option>
                {WORK_ITEM_ROLES.map((choice) => (
                  <option key={choice} value={choice}>
                    {companyRoleLabel(choice)}
                  </option>
                ))}
              </select>
            </label>
            <label className="ui-field">
              Vùng code
              <input
                type="text"
                value={areasText}
                disabled={pending}
                placeholder="vd: auth, billing"
                title={`Cách nhau bằng dấu phẩy, tối đa ${WORK_ITEM_AREAS_MAX} vùng.`}
                onChange={(event) => setAreasText(event.target.value)}
                className="ui-input"
              />
            </label>
            <label className="ui-field">
              Subagent omp
              <select
                value={agentName}
                disabled={pending}
                title={chosenAgent?.description || 'Không chọn thì dùng subagent mặc định.'}
                onChange={(event) => setAgentName(event.target.value)}
                className="ui-input"
              >
                <option value="">Mặc định</option>
                {agents.map((agent) => (
                  <option key={agent.name} value={agent.name}>
                    {agent.name}
                  </option>
                ))}
                {agentMissing ? (
                  <option value={agentName}>{agentName} (không còn trong thư mục)</option>
                ) : null}
              </select>
            </label>
          </div>
          {agentMissing ? <Note tone="warn">Subagent này không còn trong thư mục.</Note> : null}
          {scheduling === undefined ? null : (
            <>
              <div className="ui-field">
                <p id="assign-work-priority">Độ ưu tiên</p>
                <div
                  role="group"
                  aria-labelledby="assign-work-priority"
                  title="P0 làm trước. Mặc định P2."
                  className="ui-tabs self-start"
                >
                  {PRIORITY_CHOICES.map((choice) => (
                    <button
                      key={choice}
                      type="button"
                      aria-pressed={priority === choice}
                      disabled={pending}
                      onClick={() => setPriority(choice)}
                      className="ui-tab min-w-12 disabled:cursor-default"
                    >
                      {priorityLabel(choice)}
                    </button>
                  ))}
                </div>
              </div>
              <label className="ui-field">
                Xong khi…
                <textarea
                  value={acceptance}
                  rows={2}
                  disabled={pending}
                  placeholder="Không bắt buộc"
                  aria-invalid={acceptanceTooLong}
                  onChange={(event) => setAcceptance(event.target.value)}
                  className="ui-input"
                />
              </label>
              {acceptanceTooLong ? (
                <Note tone="bad">Xong khi dài quá {WORK_ITEM_ACCEPTANCE_MAX_CHARS} ký tự.</Note>
              ) : null}
              <div className="ui-field">
                <p id="assign-work-waits">Chờ việc…</p>
                <div
                  role="group"
                  aria-labelledby="assign-work-waits"
                  className="flex max-h-40 flex-wrap gap-1.5 overflow-y-auto p-0.5"
                >
                  {waitItems.length === 0 ? (
                    <p className="text-text-muted">Chưa có việc nào đang mở để chờ.</p>
                  ) : null}
                  {waitItems.map((item) => {
                    const selected = dependsOn.includes(item.id);
                    const full = !selected && dependsOn.length >= WORK_ITEM_DEPENDS_MAX;
                    return (
                      <button
                        key={item.id}
                        type="button"
                        aria-pressed={selected}
                        disabled={pending || full}
                        title={full ? `Chờ tối đa ${WORK_ITEM_DEPENDS_MAX} việc.` : undefined}
                        onClick={() => toggleWait(item.id)}
                        className="ui-chip min-h-7 disabled:cursor-default disabled:opacity-50"
                      >
                        <span>{waitItemLabel(item)}</span>
                      </button>
                    );
                  })}
                </div>
                {dependsOn.length >= WORK_ITEM_DEPENDS_MAX ? (
                  <p className="text-text-muted">Chờ tối đa {WORK_ITEM_DEPENDS_MAX} việc.</p>
                ) : null}
              </div>
            </>
          )}
          {notice ? <Note tone="bad">{notice}</Note> : null}
        </form>
      </DialogFrame>
    </div>
  );
  return createPortal(dialog, document.body);
}
