/**
 * StoppedSessionDialog: one session from "Vừa ngủ / tắt", opened to decide whether to wake it.
 *
 * It shows the session's code, what it was last asked (the newest prompts first), what the agent
 * last answered, and whether it stopped with work left; then wakes it. A sleeping herdr pane is
 * woken by herdr; an exited omp or Claude session is resumed in a new herdr tab. The optional
 * prompt goes with the wake, and the dialog closes only once the server confirms it.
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

import type { ProjectTreeNode } from '../../../../core/src/messages.js';
import { failureNotice } from '../commandResults.js';
import type { CompanyClient } from '../companyClient.js';
import { CompanyButton } from '../components/CompanyButton.js';
import { Chip, DialogFrame, Note, Section } from '../components/ui.js';
import { useNow } from '../useNow.js';
import { type ProjectStore, type ProjectWakeTarget, waitForProjectWake } from './projectStore.js';
import {
  isEndedNode,
  sessionCode,
  sessionDisplayName,
  sessionFaceHue,
  sessionFaceMood,
  stoppedLabel,
  stoppedWakeKind,
} from './projectTreeView.js';
import { SessionFace } from './SessionFace.js';

/** The server's limit on a wake prompt, in characters. */
const WAKE_PROMPT_MAX_CHARS = 4000;

export interface StoppedSessionDialogProps {
  readonly node: ProjectTreeNode;
  readonly client: CompanyClient;
  readonly store: ProjectStore;
  readonly onClose: () => void;
  /** The wake went through: the session runs here now. */
  readonly onWoken: (target: ProjectWakeTarget) => void;
}

export function StoppedSessionDialog({
  node,
  client,
  store,
  onClose,
  onWoken,
}: StoppedSessionDialogProps) {
  const now = useNow();
  const [draft, setDraft] = useState('');
  const [pending, setPending] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [opener] = useState<Element | null>(() => document.activeElement);
  const promptRef = useRef<HTMLTextAreaElement>(null);
  const wakeKind = stoppedWakeKind(node);
  const formId = useId();
  const code = sessionCode(node);
  const label = stoppedLabel(node, now);
  const progress = node.progress;
  // The first request has its own line; the newest prompts list the others, newest first.
  const recent = (node.recentRequests ?? []).filter((text) => text !== node.request);

  useEffect(() => {
    promptRef.current?.focus();
    return () => {
      if (opener instanceof HTMLElement && opener !== document.body && opener.isConnected)
        opener.focus();
    };
  }, [opener]);

  async function wake(event: FormEvent<HTMLFormElement>): Promise<void> {
    event.preventDefault();
    const sessionId = node.sessionId;
    if (pending || wakeKind === null || sessionId === undefined) return;
    setPending(true);
    setNotice(null);
    const text = draft.trim();
    if (wakeKind === 'pane') {
      const verdict = await client.waitForCommand(
        client.herdrWake(sessionId, text === '' ? undefined : text),
      );
      if (verdict.ok) {
        onWoken({ paneId: verdict.paneId ?? sessionId });
        return;
      }
      setNotice(failureNotice(verdict, 'Không đánh thức được.'));
    } else {
      const outcome = await waitForProjectWake(
        store,
        store.wakeSession(sessionId, text),
        sessionId,
      );
      if ('target' in outcome) {
        onWoken(outcome.target);
        return;
      }
      if ('refusal' in outcome) setNotice(outcome.refusal);
    }
    setPending(false);
  }

  function copyCode(): void {
    if (code === null) return;
    void navigator.clipboard.writeText(code.full).then(
      () => setCopied(true),
      () => setNotice('Không chép được mã: hãy bôi đen và chép tay.'),
    );
  }

  function onKeyDown(event: ReactKeyboardEvent<HTMLDivElement>): void {
    if (event.key !== 'Escape' || event.nativeEvent.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    onClose();
  }

  const dialog = (
    // The company scale (spacing, text sizes) and reduced motion live on .company-ui.
    <div className="company-ui">
      <DialogFrame
        title={
          <span className="flex min-w-0 items-center gap-2" title={sessionDisplayName(node)}>
            <SessionFace
              mood={sessionFaceMood(node)}
              hue={sessionFaceHue(node.sessionId ?? node.id)}
            />
            <span className="truncate">{sessionDisplayName(node)}</span>
          </span>
        }
        titleId="stopped-session-title"
        scrimLabel="Đóng chi tiết phiên"
        data-testid="stopped-session-dialog"
        onClose={onClose}
        onKeyDown={onKeyDown}
        {...(wakeKind === null
          ? {}
          : {
              foot: (
                <CompanyButton type="submit" form={formId} variant="accent" disabled={pending}>
                  {pending ? 'Đang đánh thức…' : 'Đánh thức'}
                </CompanyButton>
              ),
            })}
      >
        <div className="flex min-w-0 flex-wrap items-center gap-1.5">
          <Chip>{isEndedNode(node) ? 'Đã tắt' : 'Ngủ đông'}</Chip>
          {node.engine !== undefined && node.engine !== 'herdr' && <Chip>{node.engine}</Chip>}
          {label !== '' && <span className="ui-meta">{label}</span>}
        </div>
        {node.path !== undefined && (
          <p className="shrink-0 truncate font-mono text-xs text-text-muted" title={node.path}>
            {node.path}
          </p>
        )}

        {code !== null && (
          <p className="flex flex-wrap items-center gap-2 text-xs text-text-muted">
            Mã phiên
            <code
              className="min-w-0 break-all rounded-lg bg-well px-2 py-0.5 font-mono text-text"
              data-testid="stopped-session-code"
            >
              {code.full}
            </code>
            <CompanyButton type="button" size="sm" onClick={copyCode}>
              {copied ? 'Đã chép' : 'Chép mã'}
            </CompanyButton>
          </p>
        )}

        {node.interrupted !== undefined && (
          <p className="ui-note" data-tone="bad">
            Bị ngắt: {node.interrupted}
          </p>
        )}
        {progress !== undefined && (
          <p className="text-xs text-text-secondary">
            Tiến độ {progress.done}/{progress.total}
            {progress.current === undefined ? '' : `, đang làm: ${progress.current}`}
          </p>
        )}
        {progress?.blocked !== undefined && (
          <p className="ui-note" data-tone="bad">
            Kẹt: {progress.blocked}
          </p>
        )}

        <Section title="Agent làm gì gần nhất">
          <p
            className="ui-code max-h-48 font-sans! whitespace-pre-wrap break-words"
            data-testid="stopped-session-reply"
          >
            {node.lastReply ?? 'Transcript chưa có câu trả lời nào của agent.'}
          </p>
        </Section>

        <Section title="Prompt gần nhất">
          {recent.length === 0 && node.request === undefined ? (
            <p className="text-xs text-text-muted">Transcript chưa có prompt nào.</p>
          ) : (
            <ol className="flex flex-col gap-1 text-xs" data-testid="stopped-session-prompts">
              {recent.map((text, index) => (
                <li
                  key={index}
                  className="break-words rounded-xl bg-well px-3 py-1.5 text-text-secondary"
                >
                  <span className="mr-1 text-text-muted">
                    {index === 0 ? 'Mới nhất:' : `${index + 1}.`}
                  </span>
                  {text}
                </li>
              ))}
              {node.request !== undefined && (
                <li className="break-words rounded-xl bg-well px-3 py-1.5 text-text">
                  <span className="mr-1 text-text-muted">Việc ban đầu:</span>
                  {node.request}
                </li>
              )}
            </ol>
          )}
        </Section>

        {notice !== null && <Note tone="warn">{notice}</Note>}

        {wakeKind === null ? (
          <p className="text-xs text-text-muted">
            Board chỉ đánh thức được pane herdr đang ngủ và phiên omp hoặc Claude đã tắt.
          </p>
        ) : (
          <form id={formId} onSubmit={(event) => void wake(event)} className="flex flex-col">
            <textarea
              ref={promptRef}
              aria-label="Lời nhắc khi đánh thức"
              rows={2}
              value={draft}
              maxLength={WAKE_PROMPT_MAX_CHARS}
              disabled={pending}
              onChange={(event) => setDraft(event.target.value)}
              placeholder="Lời nhắc (không bắt buộc), ví dụ: làm tiếp việc dở"
              className="ui-input"
            />
          </form>
        )}
      </DialogFrame>
    </div>
  );

  return createPortal(dialog, document.body);
}
