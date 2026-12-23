import type { Contract, VerificationEvidence } from '../../../../core/src/company.js';
import { buildContractPlanView, type ContractPlanView } from '../contractPlanView.js';
import { contractStatusLabel, taskStatusLabel } from '../statusLabels.js';
import { CompanyButton } from './CompanyButton.js';
import { Icon } from './Icon.js';
import { Chip } from './ui.js';

/**
 * ContractPlanPanel: the plan the user reads BEFORE approving.
 *
 * It shows the goals in the user's own words, the phases in order, each task
 * with its dependencies and the exact paths it may write, and the acceptance
 * criteria with their evidence state. When the plan has a hole, the approve
 * button is disabled and the gap is spelled out — the user is not asked to
 * approve something the panel cannot justify.
 */

export interface ContractPlanPanelProps {
  contract: Contract;
  /** Criterion -> verification command ids, as the Contract declares them. */
  commandsByCriterion?: ReadonlyMap<string, readonly string[]>;
  evidence?: readonly VerificationEvidence[];
  onApprove?: (revision: number) => void;
  onReject?: (revision: number) => void;
}

const ACCEPTANCE_LABEL: Record<ContractPlanView['acceptance'][number]['state'], string> = {
  passed: 'đạt',
  failed: 'thất bại',
  not_run: 'chưa chạy',
};

export function ContractPlanPanel({
  contract,
  commandsByCriterion,
  evidence,
  onApprove,
  onReject,
}: ContractPlanPanelProps) {
  const view = buildContractPlanView(contract, commandsByCriterion, evidence);

  return (
    <div className="flex min-w-0 flex-col gap-4 px-3 pb-3 text-xs" data-testid="contract-plan">
      <header className="flex items-center justify-between gap-2">
        <h2 className="text-sm font-semibold text-text">
          {view.code} <span className="ui-count">bản sửa {view.revision}</span>
        </h2>
        <Chip>{contractStatusLabel(view.status)}</Chip>
      </header>

      <dl className="ui-facts tabular-nums">
        <dt>Mục tiêu</dt>
        <dd>
          {view.summary.coveredRequirementCount}/{view.summary.requirementCount} đã lên kế hoạch
        </dd>
        <dt>Nhiệm vụ</dt>
        <dd>{view.summary.taskCount}</dd>
        <dt>Phạm vi ghi</dt>
        <dd>{view.summary.scopeCount}</dd>
      </dl>

      <section aria-label="Mục tiêu" className="ui-section">
        <h3 className="ui-section-title">Điều bạn đã yêu cầu</h3>
        <ul className="flex flex-col gap-1.5 text-sm">
          {view.goals.map((goal) => (
            <li key={goal.id} className="flex items-start gap-2">
              <span
                aria-hidden="true"
                className={`mt-0.5 shrink-0 ${goal.covered ? 'text-status-success' : 'text-warning'}`}
              >
                {goal.covered ? <Icon name="check" /> : '○'}
              </span>
              <span className="min-w-0 flex-1 break-words text-text">{goal.text}</span>
              {goal.taskCodes.length > 0 && (
                <span className="shrink-0 text-xs text-text-muted">
                  {goal.taskCodes.join(', ')}
                </span>
              )}
            </li>
          ))}
        </ul>
      </section>

      {view.phases.map((phase) => (
        <section key={phase.id} aria-label={`Giai đoạn ${phase.ordinal}`} className="ui-section">
          <h3 className="ui-section-title">
            {phase.ordinal}. {phase.title}
          </h3>
          <ul className="flex flex-col gap-1.5">
            {phase.tasks.map((task) => (
              <li key={task.code} className="flex flex-col gap-0.5 rounded-[12px] bg-raised p-2.5">
                <div className="flex items-start justify-between gap-2">
                  <span className="min-w-0 text-sm break-words text-text">
                    <span className="text-text-muted">{task.code}</span> {task.title}
                  </span>
                  <span className="shrink-0 text-text-muted">{taskStatusLabel(task.status)}</span>
                </div>
                {task.writeScopes.length > 0 && (
                  <p className="break-all text-text-muted">
                    ghi: <span className="font-mono text-text">{task.writeScopes.join(', ')}</span>
                  </p>
                )}
                {task.readScopes.length > 0 && (
                  <p className="break-all text-text-muted">
                    đọc: <span className="font-mono text-text">{task.readScopes.join(', ')}</span>
                  </p>
                )}
                {task.dependsOnCodes.length > 0 && (
                  <p className="text-text-muted">sau: {task.dependsOnCodes.join(', ')}</p>
                )}
              </li>
            ))}
          </ul>
        </section>
      ))}

      {view.acceptance.length > 0 && (
        <section aria-label="Tiêu chí nghiệm thu" className="ui-section">
          <h3 className="ui-section-title">Cách chúng ta biết nó đã hoàn thành</h3>
          <ul className="flex flex-col gap-1.5 text-sm">
            {view.acceptance.map((criterion) => (
              <li key={criterion.id} className="flex items-start gap-2">
                <Chip
                  tone={
                    criterion.state === 'passed'
                      ? 'good'
                      : criterion.state === 'failed'
                        ? 'bad'
                        : 'plain'
                  }
                >
                  {ACCEPTANCE_LABEL[criterion.state]}
                </Chip>
                <span className="min-w-0 flex-1 break-words text-text">
                  {criterion.description}
                </span>
                {criterion.required && (
                  <span className="shrink-0 text-xs text-text-muted">bắt buộc</span>
                )}
              </li>
            ))}
          </ul>
        </section>
      )}

      {!view.canApprove && (
        <section aria-label="Vì sao chưa thể phê duyệt" className="ui-note" data-tone="warn">
          <h3 className="w-full font-semibold">Chưa sẵn sàng phê duyệt</h3>
          <ul className="list-inside list-disc text-sm text-text">
            {view.approvalBlockers.map((blocker) => (
              <li key={blocker}>{blocker}</li>
            ))}
          </ul>
        </section>
      )}

      {onApprove !== undefined && onReject !== undefined && (
        <footer className="sticky bottom-0 flex flex-wrap justify-end gap-2 bg-panel py-2">
          <CompanyButton className="text-danger" onClick={() => onReject(view.revision)}>
            Từ chối
          </CompanyButton>
          <CompanyButton
            variant="accent"
            disabled={!view.canApprove}
            onClick={() => onApprove(view.revision)}
          >
            Duyệt và chạy
          </CompanyButton>
        </footer>
      )}
    </div>
  );
}
