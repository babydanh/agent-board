/**
 * ReportPanel: what the company did, mapped back to what was asked.
 *
 * The shape is fixed on purpose: what you asked for, what was executed, what
 * changed, what proved it, and what the Advisor said. Every line points at
 * something the server holds -- a task, an attempt, an evidence record, a diff
 * artifact -- because a report that only says "done" cannot be checked against
 * the prompt that caused it.
 */

import type {
  CompanyReport,
  Contract,
  VerificationEvidence,
} from '../../../../core/src/company.js';
import { companyRoleLabel } from '../roleProfiles.js';
import { changeKindLabel, requirementOutcomeLabel, sessionStatusLabel } from '../statusLabels.js';
import { AgentFace } from './AgentFace.js';
import { CompanyButton } from './CompanyButton.js';
import { Chip, Section, type Tone } from './ui.js';

const OUTCOME_TONE: Readonly<Record<string, Tone>> = {
  satisfied: 'good',
  failed: 'bad',
  blocked: 'warn',
  in_progress: 'info',
};

export interface ReportPanelProps {
  report: CompanyReport;
  contract: Contract | undefined;
  evidence: Record<string, VerificationEvidence>;
  onOpenArtifact: (artifactId: string) => void;
}

export function ReportPanel({ report, contract, evidence, onOpenArtifact }: ReportPanelProps) {
  const taskCode = (taskId: string) =>
    contract?.tasks.find((task) => task.id === taskId)?.code ?? taskId;

  return (
    <div className="flex min-w-0 flex-col gap-4 text-xs" data-testid="report-panel">
      <Section title="Điều bạn đã yêu cầu">
        <ul className="flex flex-col gap-1.5 text-sm text-text">
          {report.requirements.map((requirement) => {
            const source = contract?.requirements.find(
              (entry) => entry.id === requirement.requirementId,
            );
            return (
              <li key={requirement.requirementId} className="flex min-w-0 items-start gap-2">
                <span className="min-w-0 flex-1 break-words">
                  {source?.text ?? requirement.requirementId}
                  <span className="block text-xs text-text-muted">
                    qua {requirement.taskIds.map(taskCode).join(', ') || 'không có nhiệm vụ'}
                  </span>
                </span>
                <Chip tone={OUTCOME_TONE[requirement.result] ?? 'plain'}>
                  {requirementOutcomeLabel(requirement.result)}
                </Chip>
              </li>
            );
          })}
        </ul>
      </Section>

      <Section title="Thay đổi liên quan">
        {report.relatedChanges.length === 0 && (
          <p className="text-text-muted">Không có tệp nào bị thay đổi.</p>
        )}
        <ul className="flex flex-col gap-1.5">
          {report.relatedChanges.map((change) => (
            <li key={change.path} className="flex flex-wrap items-center gap-x-2 gap-y-1">
              <span className="text-text-muted">{changeKindLabel(change.kind)}</span>
              <span className="min-w-0 flex-1 break-all font-mono text-text">{change.path}</span>
              {change.diffArtifactId && (
                <CompanyButton
                  size="sm"
                  onClick={() => onOpenArtifact(change.diffArtifactId ?? '')}
                >
                  Khác biệt
                </CompanyButton>
              )}
              <span className="w-full text-text-muted">{change.summary}</span>
            </li>
          ))}
        </ul>
      </Section>

      <Section title="Bằng chứng kiểm chứng">
        {report.verificationEvidenceIds.length === 0 && (
          <p className="text-text-muted">Chưa ghi nhận kiểm chứng nào.</p>
        )}
        <ul className="flex flex-col gap-1.5">
          {report.verificationEvidenceIds.map((evidenceId) => {
            const record = evidence[evidenceId];
            if (!record) {
              return (
                <li key={evidenceId} className="break-all text-text-muted">
                  bằng chứng {evidenceId} chưa tới
                </li>
              );
            }
            return (
              <li key={evidenceId} className="flex flex-wrap items-center gap-x-2 gap-y-1">
                <span className="min-w-0 flex-1 break-all font-mono text-text">
                  {record.command.executable} {record.command.argv.join(' ')}
                </span>
                <span className={record.exitCode === 0 ? 'text-status-success' : 'text-danger'}>
                  {record.signal ? `tín hiệu ${record.signal}` : `mã thoát ${record.exitCode}`}
                </span>
                {record.stdoutArtifactId && (
                  <CompanyButton
                    size="sm"
                    onClick={() => onOpenArtifact(record.stdoutArtifactId ?? '')}
                  >
                    đầu ra
                  </CompanyButton>
                )}
                {record.stderrArtifactId && (
                  <CompanyButton
                    size="sm"
                    onClick={() => onOpenArtifact(record.stderrArtifactId ?? '')}
                  >
                    đầu lỗi
                  </CompanyButton>
                )}
              </li>
            );
          })}
        </ul>
      </Section>

      <Section title="Ghi chú của cố vấn">
        {report.advisorNotes.length === 0 && (
          <p className="text-text-muted">Không có ghi chú kiến trúc nào.</p>
        )}
        <ul className="flex list-inside list-disc flex-col gap-1 text-text">
          {report.advisorNotes.map((note) => (
            <li key={note}>{note}</li>
          ))}
        </ul>
      </Section>

      <Section title="Các phiên và mô hình">
        <ul className="ui-list">
          {report.sessions.map((session) => (
            <li key={session.sessionId} className="ui-row">
              <span className="ui-lead">
                <AgentFace
                  id={session.sessionId}
                  tone={session.status === 'failed' ? 'error' : 'idle'}
                />
              </span>
              <span className="ui-words">
                <span className="ui-name">{companyRoleLabel(session.role)}</span>
                <span className="ui-meta" title={`${session.sessionId}, kỳ ${session.runEpoch}`}>
                  {session.effectiveModel ?? session.requestedModel}, kỳ {session.runEpoch},{' '}
                  {session.sessionId}
                </span>
              </span>
              <Chip>{sessionStatusLabel(session.status)}</Chip>
            </li>
          ))}
        </ul>
      </Section>
    </div>
  );
}
