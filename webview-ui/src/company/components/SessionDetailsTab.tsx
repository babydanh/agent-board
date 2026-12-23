/**
 * SessionDetailsTab: everything about a session that is not its work or its
 * activity. Identity, model and context, cost, the task report, and the info
 * snapshot each appear here once, and nowhere else in the drawer.
 *
 * The header distinguishes what was REQUESTED from what is EFFECTIVE: the two
 * can differ, and blurring them would hide a model the session is not running.
 */

import type { CompanyClient } from '../companyClient.js';
import type { CompanyViewState } from '../companyState.js';
import { companyRoleLabel } from '../roleProfiles.js';
import { sessionStatusLabel } from '../statusLabels.js';
import { contextOccupancy } from '../usageView.js';
import { SessionInfoTab } from './AgentInfoTab.js';
import { TaskReport } from './TaskReport.js';
import { Meter, Section } from './ui.js';
import { UsageTab } from './UsageTab.js';

export interface SessionDetailsTabProps {
  client: CompanyClient;
  state: CompanyViewState;
  sessionId: string;
  /** The task the drawer is about, or null when it shows the session itself. */
  taskId: string | null;
  onOpenArtifact: (artifactId: string) => void;
}

export function SessionDetailsTab({
  client,
  state,
  sessionId,
  taskId,
  onOpenArtifact,
}: SessionDetailsTabProps) {
  const session = state.sessions[sessionId];
  if (session === undefined) return null;
  const occupancy = contextOccupancy(session);
  const reportTaskId = taskId ?? session.activeTaskId ?? null;
  const percent = occupancy === null ? null : Math.round(occupancy * 100);
  const otherModel =
    session.effectiveModel && session.effectiveModel !== session.requestedModel
      ? session.effectiveModel
      : null;
  return (
    <div className="flex flex-col gap-5 p-3 text-xs">
      <Section title="Mô hình & ngữ cảnh">
        <dl className="ui-facts">
          <dt>Đã yêu cầu</dt>
          <dd>{session.requestedModel}</dd>
          {otherModel !== null && (
            <>
              <dt>Đang chạy</dt>
              <dd className="text-warning">{otherModel}</dd>
            </>
          )}
        </dl>
        {occupancy === null ? (
          <p className="text-text-muted">Chưa có số liệu ngữ cảnh.</p>
        ) : (
          <div className="flex items-center gap-2">
            <Meter label="Ngữ cảnh đã dùng" share={occupancy} />
            <span className="shrink-0 tabular-nums text-text-muted">{percent}%</span>
          </div>
        )}
      </Section>

      <Section title="Phiên">
        <dl className="ui-facts">
          <dt>Mã</dt>
          <dd>{session.code}</dd>
          <dt>Trạng thái</dt>
          <dd>{sessionStatusLabel(session.status)}</dd>
          <dt>Vai trò</dt>
          <dd>{companyRoleLabel(session.role)}</dd>
          <dt>Kỳ chạy</dt>
          <dd className="tabular-nums">{session.runEpoch}</dd>
          {session.nativeSessionId && (
            <>
              <dt>Phiên gốc</dt>
              <dd
                className="truncate font-mono"
                title={session.nativeSessionPath ?? session.nativeSessionId}
              >
                {session.nativeSessionId}
              </dd>
            </>
          )}
        </dl>
      </Section>

      <Section title="Chi phí">
        <UsageTab client={client} sessionId={sessionId} />
      </Section>

      <Section title="Báo cáo">
        <TaskReport state={state} taskId={reportTaskId} onOpenArtifact={onOpenArtifact} />
      </Section>

      <Section title="Thông tin">
        <SessionInfoTab client={client} state={state} sessionId={sessionId} hideModel />
      </Section>
    </div>
  );
}
