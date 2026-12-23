/**
 * SessionInsightPanels: what OMP reports about a running session, read-only.
 * The Việc tab lists OMP's todo list, the plan mode and the subagents it has
 * spawned; the progress label is the one-line form for cards and sidebars.
 * Editing stays in the terminal. Once the session stops, nothing here is shown,
 * so a stale insight never reads as current.
 */

import type {
  CompanySessionSubagent,
  CompanySessionSummary,
  CompanySessionTodo,
  CompanySessionTodoTask,
} from '../../../../core/src/messages.js';
import {
  liveSessionInsight,
  planModeLabel,
  sessionProgressLabel,
  SUBAGENT_STATUS_LABELS,
  subagentSummary,
  TODO_STATUS_LABELS,
  todoProgress,
} from '../sessionInsightView.js';
import { AgentFace } from './AgentFace.js';
import type { DotTone } from './StatusDot.js';
import { Chip, type Tone } from './ui.js';

type InsightSession = Pick<CompanySessionSummary, 'status' | 'insight'>;

export function SessionInsightTab({ session }: { session: InsightSession }) {
  const insight = liveSessionInsight(session);
  if (insight === undefined) {
    return <p className="text-xs text-text-muted">OMP chưa báo việc nào.</p>;
  }
  return (
    <div className="flex flex-col gap-4 text-xs">
      {insight.planMode === 'none' ? null : (
        <span className="ui-chip self-start">{planModeLabel(insight.planMode)}</span>
      )}
      {insight.todo === undefined ? null : <TodoList todo={insight.todo} />}
      {insight.subagents.length === 0 ? null : <SubagentList subagents={insight.subagents} />}
    </div>
  );
}

export function SessionProgressLabel({ session }: { session: InsightSession }) {
  const insight = liveSessionInsight(session);
  const label = insight === undefined ? undefined : sessionProgressLabel(insight);
  if (label === undefined) return null;
  return <span className="text-xs text-text-muted">{label}</span>;
}

const TODO_TONE: Readonly<Record<CompanySessionTodoTask['status'], Tone>> = {
  pending: 'plain',
  in_progress: 'accent',
  completed: 'good',
  abandoned: 'plain',
  blocked: 'warn',
};

const SUBAGENT_FACE: Readonly<Record<CompanySessionSubagent['status'], DotTone>> = {
  pending: 'idle',
  running: 'working',
  completed: 'done',
  failed: 'error',
  aborted: 'parked',
};

function TodoList({ todo }: { todo: CompanySessionTodo }) {
  const progress = todoProgress(todo);
  return (
    <section aria-label="Danh sách việc" className="ui-section">
      <h4 className="ui-section-title">
        Việc{' '}
        <span className="ui-count">
          {progress.done}/{progress.total}
        </span>
      </h4>
      {progress.active === undefined ? null : (
        <p className="text-text">Đang làm: {progress.active}</p>
      )}
      {todo.phases.map((phase, phaseIndex) => (
        <div key={`phase-${phaseIndex}`} className="flex flex-col gap-1">
          <p className="text-text-muted">{phase.name}</p>
          {phase.tasks.map((task, taskIndex) => (
            <p key={`task-${phaseIndex}-${taskIndex}`} className="flex items-start gap-2 text-text">
              <Chip tone={TODO_TONE[task.status]}>{TODO_STATUS_LABELS[task.status]}</Chip>
              <span className="min-w-0 flex-1 leading-[22px] break-words">
                {task.content}
                {task.blocker === undefined ? null : (
                  <span className="text-text-muted"> ({task.blocker})</span>
                )}
              </span>
            </p>
          ))}
        </div>
      ))}
    </section>
  );
}

function SubagentList({ subagents }: { subagents: readonly CompanySessionSubagent[] }) {
  const summary = subagentSummary(subagents);
  return (
    <section aria-label="Subagent" className="ui-section">
      <h4 className="ui-section-title">
        Subagent{' '}
        <span className="ui-count">
          {summary.running} đang chạy / {summary.total}
        </span>
      </h4>
      <div className="ui-list">
        {subagents.map((row) => (
          <div key={row.id} className="ui-row">
            <span className="ui-lead">
              <AgentFace id={row.id} tone={SUBAGENT_FACE[row.status]} />
            </span>
            <span className="ui-words">
              <span className="ui-name">{row.agent}</span>
              {row.currentTool === undefined ? null : (
                <span className="ui-meta">đang dùng {row.currentTool}</span>
              )}
              {row.task === undefined ? null : (
                <span className="break-words text-text-muted">{row.task}</span>
              )}
            </span>
            <span className="ui-trail">
              {row.completionPercent === undefined ? null : (
                <span className="ui-count">{row.completionPercent}%</span>
              )}
              <Chip tone={row.status === 'failed' ? 'bad' : 'plain'}>
                {SUBAGENT_STATUS_LABELS[row.status]}
              </Chip>
            </span>
          </div>
        ))}
      </div>
    </section>
  );
}
