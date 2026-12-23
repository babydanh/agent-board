/**
 * AttemptRow: one run of a task -- what it changed and the evidence the server
 * holds for it. Evidence the server has not sent yet reads as "chưa tới", never
 * as a pass.
 */

import type { Attempt, VerificationEvidence } from '../../../../core/src/company.js';
import { attemptStatusLabel, changeKindLabel } from '../statusLabels.js';
import { AgentFace } from './AgentFace.js';
import type { DotTone } from './StatusDot.js';
import { Chip, type Tone } from './ui.js';

export interface AttemptRowProps {
  attempt: Attempt;
  evidence: Record<string, VerificationEvidence>;
  onOpenArtifact: (artifactId: string) => void;
}

const ATTEMPT_LOOK: Readonly<Record<Attempt['status'], { face: DotTone; chip: Tone }>> = {
  running: { face: 'working', chip: 'info' },
  passed: { face: 'done', chip: 'good' },
  failed: { face: 'error', chip: 'bad' },
  interrupted: { face: 'parked', chip: 'plain' },
  blocked: { face: 'needs', chip: 'warn' },
};

export function AttemptRow({ attempt, evidence, onOpenArtifact }: AttemptRowProps) {
  const look = ATTEMPT_LOOK[attempt.status];
  const open = (label: string, artifactId: string) => (
    <button type="button" className="ui-chip shrink-0" onClick={() => onOpenArtifact(artifactId)}>
      {label}
    </button>
  );
  return (
    <div className="flex min-w-0 flex-col gap-1.5 rounded-[12px] bg-raised p-2.5 text-xs">
      <div className="flex min-w-0 items-center gap-2">
        <AgentFace id={attempt.sessionId} tone={look.face} />
        <span className="ui-name flex-1">lượt chạy {attempt.id.slice(0, 8)}</span>
        <Chip tone={look.chip}>{attemptStatusLabel(attempt.status)}</Chip>
      </div>
      {attempt.error && <p className="break-words text-danger">{attempt.error}</p>}
      {attempt.changes.map((change) => (
        <div key={change.path} className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
          <span className="shrink-0 text-text-muted">{changeKindLabel(change.kind)}</span>
          <span className="min-w-0 break-all font-mono text-text">{change.path}</span>
          <span className="min-w-0 flex-1 text-text-muted">{change.summary}</span>
          {change.diffArtifactId && open('khác biệt', change.diffArtifactId)}
        </div>
      ))}
      {attempt.evidenceIds.map((evidenceId) => {
        const record = evidence[evidenceId];
        if (!record) {
          return (
            <p key={evidenceId} className="text-text-muted">
              bằng chứng {evidenceId.slice(0, 8)} chưa tới
            </p>
          );
        }
        return (
          <div key={evidenceId} className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
            <span className="min-w-0 flex-1 break-all font-mono text-text-secondary">
              {record.command.executable} {record.command.argv.join(' ')}
            </span>
            <span className={record.exitCode === 0 ? 'text-status-success' : 'text-danger'}>
              {record.signal ? `tín hiệu ${record.signal}` : `mã thoát ${record.exitCode}`}
            </span>
            {record.stdoutArtifactId && open('đầu ra', record.stdoutArtifactId)}
            {record.stderrArtifactId && open('đầu lỗi', record.stderrArtifactId)}
          </div>
        );
      })}
    </div>
  );
}
