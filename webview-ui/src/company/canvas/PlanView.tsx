/**
 * PlanView: the waiting plan as a panel: each part with its number and face, why it goes where it
 * goes, its machine and model, and a way to leave it out. It only draws and reports presses.
 */

import type { CSSProperties } from 'react';

import type {
  OrchestraPlanPart,
  OrchestraRouteGroup,
  OrchestraRoutePreview,
} from '../../../../core/src/orchestra.js';
import { Icon } from '../components/Icon.js';
import { sessionFaceHue } from '../projects/projectTreeView.js';
import { SessionFace } from '../projects/SessionFace.js';
import { conductorFaceId } from './canvasModel.js';
import { HOME_NAME } from './machines.js';
import { pushLine } from './planRows.js';

/** The names Claude Code takes for its models; '' leaves the conductor's own. */
const MODELS = [
  ['', 'Mặc định'],
  ['opus', 'Opus'],
  ['sonnet', 'Sonnet'],
  ['haiku', 'Haiku'],
] as const;
/** The choice that leaves the machine to the app. */
const AUTO = 'auto';

interface RowProps {
  id: string;
  part: OrchestraPlanPart;
  number: number;
  after: string;
  group: OrchestraRouteGroup | undefined;
  machines: readonly string[];
  /** The machine chosen by hand, if one was. */
  chosen: string | undefined;
  model: string;
  omp: boolean;
  busy: boolean;
  onMachine: (jobIds: string[], machine: string | null) => void;
  onModel: (jobId: string, model: string) => void;
  onDrop: (jobId: string) => void;
}

function Row(props: RowProps) {
  const { id, part, group, chosen, busy } = props;
  const hue = sessionFaceHue(conductorFaceId(id, part.jobId));
  const where = group?.machine ?? HOME_NAME;
  return (
    <li className="cv-pr">
      <span className="cv-no">{props.number}</span>
      <span className="cv-pr-face" style={{ '--face-hue': hue } as CSSProperties}>
        <SessionFace mood="idle" hue={hue} />
      </span>
      <span className="cv-pt">
        <b>{part.title}</b>
        <small>{props.after ? `sau ${props.after}` : group?.reason}</small>
        {part.join && (
          <small className="cv-pr-join">
            {part.join === 'urgent' ? 'Chen vào việc đang làm' : 'Thêm vào việc đang làm'}
          </small>
        )}
        {part.done && <small>Xong khi: {part.done}</small>}
        {part.check && (
          <small>
            Lệnh kiểm: <code>{part.check}</code>
          </small>
        )}
      </span>
      <button
        type="button"
        className="cv-x"
        aria-label={`Bỏ việc ${part.title}`}
        disabled={busy}
        onClick={() => props.onDrop(part.jobId)}
      >
        <Icon name="close" />
      </button>
      <span className="cv-pick">
        <select
          aria-label={`Máy cho ${part.title}`}
          value={chosen === undefined ? AUTO : chosen}
          disabled={busy || !group}
          onChange={(event) =>
            group &&
            props.onMachine(group.jobIds, event.target.value === AUTO ? null : event.target.value)
          }
        >
          <option value={AUTO}>Tự chọn: {where}</option>
          <option value="">{HOME_NAME}</option>
          {props.machines.map((machine) => (
            <option key={machine} value={machine}>
              {machine}
            </option>
          ))}
        </select>
        {!props.omp && (
          <select
            aria-label={`Model cho ${part.title}`}
            value={props.model}
            disabled={busy}
            onChange={(event) => props.onModel(part.jobId, event.target.value)}
          >
            {MODELS.map(([value, words]) => (
              <option key={value} value={value}>
                {words}
              </option>
            ))}
          </select>
        )}
      </span>
      {group?.machine !== undefined && (
        // What leaves this computer can be read before the press, not only its title.
        <details open>
          <summary>Lời giao gửi sang {group.machine}</summary>
          <p>{part.task}</p>
        </details>
      )}
    </li>
  );
}

interface Props {
  id: string;
  name: string;
  /** What the conductor understood is wanted. */
  goal?: string;
  project: string;
  parts: readonly OrchestraPlanPart[];
  preview: OrchestraRoutePreview | undefined;
  /** An omp conductor's children take no model here. */
  omp: boolean;
  machines: Record<string, string>;
  models: Record<string, string>;
  busy: boolean;
  /** The preview answers the choices shown. */
  ready: boolean;
  error: string;
  onMachine: (jobIds: string[], machine: string | null) => void;
  onModel: (jobId: string, model: string) => void;
  onDrop: (jobId: string) => void;
  onRun: () => void;
  onDiscard: () => void;
  onClose: () => void;
}

export function PlanView(props: Props) {
  const { id, parts, preview, busy } = props;
  const titles = new Map(parts.map((part) => [part.jobId, part.title]));
  return (
    <section className="cv-plan" aria-label={`Kế hoạch của ${props.name}`}>
      <header>
        <span style={{ '--face-hue': sessionFaceHue(id) } as CSSProperties}>
          <SessionFace mood="idle" hue={sessionFaceHue(id)} />
        </span>
        <h2>
          Kế hoạch
          <small>
            {parts.length} con, {props.project}
          </small>
        </h2>
        <button type="button" className="cv-x" aria-label="Đóng kế hoạch" onClick={props.onClose}>
          <Icon name="close" />
        </button>
      </header>
      {props.goal && <p className="cv-plan-note">{props.goal}</p>}
      {!preview && !props.error && <p role="status">Đang chia việc…</p>}
      <ol>
        {parts.map((part, at) => (
          <Row
            key={part.jobId}
            id={id}
            part={part}
            number={at + 1}
            after={part.after
              .map((job) => titles.get(job))
              .filter(Boolean)
              .join(', ')}
            group={preview?.groups.find((group) => group.jobIds.includes(part.jobId))}
            machines={preview?.machines ?? []}
            chosen={props.machines[part.jobId]}
            model={props.models[part.jobId] ?? ''}
            omp={props.omp}
            busy={busy}
            onMachine={props.onMachine}
            onModel={props.onModel}
            onDrop={props.onDrop}
          />
        ))}
      </ol>
      {preview && (
        <p className="cv-plan-note">
          {pushLine(preview)}
          {preview.uncommitted > 0 && ` ${preview.uncommitted} tệp chưa commit ở lại đây.`}
          {preview.trouble && ` ${preview.trouble}.`}
        </p>
      )}
      {preview?.asleep
        ?.filter((machine) => preview.groups.some((group) => group.machine === machine))
        .map((machine) => (
          <p key={machine} className="cv-plan-note cv-plan-lacking">
            {machine} đang ngủ, sẽ đánh thức
          </p>
        ))}
      {Object.entries(preview?.lacking ?? {}).map(([machine, why]) => (
        <p key={machine} className="cv-plan-note cv-plan-lacking">
          {machine}: {why}
        </p>
      ))}
      {props.error && (
        <p className="cv-error" role="alert">
          {props.error}
        </p>
      )}
      <div className="cv-plan-actions">
        <button
          type="button"
          className="primary"
          disabled={busy || !preview || !props.ready}
          onClick={props.onRun}
        >
          Chạy {parts.length} con
        </button>
        <button type="button" disabled={busy} onClick={props.onDiscard}>
          Bỏ
        </button>
      </div>
    </section>
  );
}
