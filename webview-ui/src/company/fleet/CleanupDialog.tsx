import './fleet.css';

import { useState } from 'react';

import type {
  FleetCleanupItem,
  FleetCleanupProgressMessage,
  FleetOverlapWarning,
} from '../../../../core/src/messages.js';
import { CompanyButton } from '../components/CompanyButton.js';
import { Chip, DialogFrame, IconButton, Section, type Tone } from '../components/ui.js';
import { cleanupView, keyOf } from './cleanupView.js';
import type { FleetCleanupState } from './fleetStore.js';

const STEP_LABEL: Record<FleetCleanupProgressMessage['step'], string> = {
  backup: 'Sao lưu',
  tests: 'Chạy test',
  staging: 'Đưa lên staging',
  readback: 'Kiểm tra trên staging',
  clean: 'Dọn thư mục',
};

const STATUS_LABEL: Record<FleetCleanupProgressMessage['status'], { text: string; tone: Tone }> = {
  running: { text: 'đang chạy', tone: 'warn' },
  ok: { text: 'xong', tone: 'good' },
  failed: { text: 'lỗi', tone: 'bad' },
  skipped: { text: 'bỏ qua', tone: 'plain' },
};

export interface CleanupDialogProps {
  readonly cleanup: FleetCleanupState;
  readonly overlaps: readonly FleetOverlapWarning[];
  readonly onRefresh: () => void;
  readonly onStart: (
    staging: { machine: string; path: string; branch: string }[],
    junk: { machine: string; path: string }[],
  ) => void;
  readonly onClose: () => void;
  /** Tick keys to start with; the dialog itself always starts with nothing ticked. */
  readonly initialTicked?: readonly string[];
}

function ItemRow({
  item,
  checked,
  disabled,
  onToggle,
}: {
  item: FleetCleanupItem;
  checked: boolean;
  disabled: boolean;
  onToggle: () => void;
}) {
  return (
    <li>
      <label className="ui-row cursor-pointer items-start hover:bg-raised">
        <input
          type="checkbox"
          checked={checked}
          disabled={disabled}
          onChange={onToggle}
          className="mt-1"
        />
        <span className="ui-words">
          <span className="ui-name">
            <span className="font-mono">{item.branch ?? '(không có nhánh)'}</span>{' '}
            <span className="ui-count font-mono">{item.machine}</span>
          </span>
          <span className="font-mono text-xs break-all text-text-muted">{item.path}</span>
          <span className="text-xs break-words text-text-secondary">{item.reason}</span>
        </span>
      </label>
    </li>
  );
}

function ProgressList({ events }: { events: readonly FleetCleanupProgressMessage[] }) {
  if (events.length === 0) return <p className="ui-meta">Đang bắt đầu…</p>;
  return (
    <ul className="ui-list">
      {events.map((event, index) => {
        const status = STATUS_LABEL[event.status];
        return (
          <li
            key={`${event.machine}${event.path}${event.step}${index}`}
            className="ui-row fleet-row"
          >
            <span className="ui-words">
              <span className="ui-name font-mono">{event.branch ?? event.path}</span>
              <span className="ui-meta">{STEP_LABEL[event.step]}</span>
            </span>
            <Chip tone={status.tone}>{status.text}</Chip>
            {event.detail !== undefined && (
              <span className="fleet-more text-xs break-words text-text-muted">{event.detail}</span>
            )}
          </li>
        );
      })}
    </ul>
  );
}

export function CleanupDialog({
  cleanup,
  overlaps,
  onRefresh,
  onStart,
  onClose,
  initialTicked = [],
}: CleanupDialogProps) {
  const [ticked, setTicked] = useState<ReadonlySet<string>>(() => new Set(initialTicked));
  const plan = cleanup.plan;
  const run = cleanup.run;
  const running = run !== null && run.done === null;
  const view = cleanupView(plan, ticked, overlaps);
  const toggle = (item: FleetCleanupItem): void => {
    const next = new Set(ticked);
    const key = keyOf(item);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    setTicked(next);
  };
  const start = (): void =>
    onStart(
      view.staging.map((item) => ({
        machine: item.machine,
        path: item.path,
        branch: item.branch as string,
      })),
      view.junk.map((item) => ({ machine: item.machine, path: item.path })),
    );

  return (
    <DialogFrame
      title="Dọn & lên staging"
      titleId="fleet-cleanup-title"
      width={640}
      onClose={onClose}
      head={
        <IconButton
          icon="refresh"
          label="Tải lại kế hoạch"
          disabled={running}
          onClick={onRefresh}
        />
      }
      foot={
        <CompanyButton
          type="button"
          variant="accent"
          disabled={!view.canStart || running}
          onClick={start}
        >
          Bắt đầu
        </CompanyButton>
      }
    >
      {cleanup.error !== null && (
        <p role="alert" className="ui-note" data-tone="bad">
          {cleanup.error}
        </p>
      )}
      {plan === null ? (
        <p className="ui-meta">
          {cleanup.planRequestId === null ? 'Chưa tải kế hoạch.' : 'Đang đọc các máy cloud…'}
        </p>
      ) : (
        <>
          <p
            className="text-xs text-text-muted"
            title="Chưa chọn gì thì chưa chạy gì. Nhánh lên staging từng cái một; thư mục rác được sao lưu rồi mới dọn, và không bao giờ ép xóa."
          >
            Sao lưu trước khi dọn, không ép xóa.
          </p>
          <Section title="Nhánh có việc dở" aside={plan.staging.length}>
            {plan.staging.length === 0 ? (
              <p className="ui-meta">Không có.</p>
            ) : (
              <ul className="ui-list">
                {plan.staging.map((item) => (
                  <ItemRow
                    key={keyOf(item)}
                    item={item}
                    checked={ticked.has(keyOf(item))}
                    disabled={running}
                    onToggle={() => toggle(item)}
                  />
                ))}
              </ul>
            )}
          </Section>
          <Section title="Thư mục rác" aside={plan.junk.length}>
            {plan.junk.length === 0 ? (
              <p className="ui-meta">Không có.</p>
            ) : (
              <ul className="ui-list">
                {plan.junk.map((item) => (
                  <ItemRow
                    key={keyOf(item)}
                    item={item}
                    checked={ticked.has(keyOf(item))}
                    disabled={running}
                    onToggle={() => toggle(item)}
                  />
                ))}
              </ul>
            )}
          </Section>
          {plan.kept.length > 0 && (
            <details className="text-xs">
              <summary className="cursor-pointer text-text-muted">
                Giữ lại, không đụng tới ({plan.kept.length})
              </summary>
              <ul className="ui-list mt-1">
                {plan.kept.map((item) => (
                  <li key={keyOf(item)} className="px-2 py-1 break-words text-text-muted">
                    <span className="font-mono text-text">{item.branch ?? item.path}</span>{' '}
                    {item.machine}: {item.reason}
                  </li>
                ))}
              </ul>
            </details>
          )}
        </>
      )}
      {view.blocked.length > 0 && (
        <p role="alert" className="ui-note" data-tone="bad">
          Chưa thể bắt đầu:{' '}
          {view.blocked
            .map(
              (pair) =>
                `${pair.a.branch} ↔ ${pair.b.branch} (${pair.verdict === 'conflict' ? 'xung đột' : 'chưa kiểm xong'})`,
            )
            .join('; ')}
          . Bỏ tick một trong hai hoặc gỡ xung đột trước.
        </p>
      )}
      {run !== null && <ProgressList events={run.events} />}
      {run?.done != null && (
        <div role="status" className="flex flex-col gap-1.5 text-xs">
          {run.done.refused !== undefined && <p className="text-danger">{run.done.refused}</p>}
          <div className="flex flex-wrap gap-1.5">
            <Chip tone="good">{run.done.staged} nhánh đã lên staging</Chip>
            <Chip>{run.done.cleaned} thư mục đã dọn</Chip>
            <Chip tone={run.done.failed > 0 ? 'bad' : 'plain'}>{run.done.failed} lỗi</Chip>
            <Chip>{run.done.skipped} bỏ qua</Chip>
          </div>
          <p className="text-text-muted">
            Chưa lên main hay production. Muốn lên production, bạn cần ra lệnh riêng.
          </p>
        </div>
      )}
    </DialogFrame>
  );
}
