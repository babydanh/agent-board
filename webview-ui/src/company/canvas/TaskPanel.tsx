/** TaskPanel: all the work beside the canvas, by who gave it: what is over, under way and to come. */

import { gsap } from 'gsap';
import { type CSSProperties, useLayoutEffect, useMemo, useRef, useState } from 'react';

import type { Orchestra } from '../../../../core/src/orchestra.js';
import { Icon } from '../components/Icon.js';
import { sessionFaceHue } from '../projects/projectTreeView.js';
import { conductorFaceId } from './canvasModel.js';
import { quiet } from './motion.js';
import { Place } from './Place.js';
import { StateIcon } from './StateIcon.js';
import { type Task, type TaskGroup, taskGroups, wordsOf } from './tasks.js';

const SECONDS = 0.3;

interface Props {
  orchestras: readonly Orchestra[];
  /** Brings the tile of who has the work into sight; `under` is the tile it hangs from. */
  onFind: (task: Task, under: string) => void;
  onClose: () => void;
  /** Takes work that is over from the list; without `jobId` all of it. Not on a shared link. */
  onForget?: (id: string, jobId?: string) => void;
  /** Stops work that has not begun. */
  onDrop?: (id: string, jobId: string) => void;
}

const isOver = ({ state }: Task) => state === 'done' || state === 'failed' || state === 'stopped';

/** A row that changed its place glides there; only when the order changes, not at each line. */
function useGlide(order: string) {
  const list = useRef<HTMLDivElement>(null);
  const last = useRef(new Map<string, number>());
  useLayoutEffect(() => {
    const rows = Array.from(list.current?.querySelectorAll<HTMLElement>('[data-row]') ?? []);
    const before = last.current;
    last.current = new Map(rows.map((row) => [row.dataset.row!, row.offsetTop]));
    if (before.size === 0 || quiet()) return;
    const moved = rows.flatMap((row) => {
      const was = before.get(row.dataset.row!);
      return was === undefined || was === row.offsetTop ? [] : [{ row, y: was - row.offsetTop }];
    });
    const tweens = moved.map(({ row, y }) =>
      gsap.fromTo(
        row,
        { y },
        { y: 0, duration: SECONDS, ease: 'power2.out', clearProps: 'transform' },
      ),
    );
    return () => tweens.forEach((tween) => tween.progress(1).kill());
  }, [order]);
  return list;
}

type RowProps = { task: Task; group: TaskGroup } & Pick<Props, 'onFind' | 'onForget' | 'onDrop'>;

function Row({ task, group, onFind, onForget, onDrop }: RowProps) {
  const { state, title, note, steps, done, total } = task;
  const find = () => onFind(task, conductorFaceId(group.id));
  const head = (
    <>
      <StateIcon state={state} label={wordsOf(state)} />
      <span>
        <b>{title}</b>
        <small>
          {task.machine !== undefined && <Place machine={task.machine || undefined} />} {note}
        </small>
      </span>
      {total > 0 && (
        <em>
          {done}/{total}
        </em>
      )}
    </>
  );
  const shown = { className: 'cv-task', 'data-state': state };
  const body =
    steps.length === 0 ? (
      <button type="button" {...shown} onClick={find}>
        {head}
      </button>
    ) : (
      <details {...shown} open={state === 'run' || state === 'ask'}>
        <summary onClick={find}>{head}</summary>
        <ul>
          {steps.map((step, at) => (
            <li key={at} data-state={step.state}>
              <StateIcon state={step.state} label={wordsOf(step.state)} />
              <span>{step.text}</span>
            </li>
          ))}
        </ul>
      </details>
    );
  return (
    <div className="cv-task-row" data-row={`${group.id}:${task.jobId}`}>
      {body}
      {onForget && isOver(task) && (
        <button
          type="button"
          className="cv-task-forget"
          title="Xoá khỏi danh sách, tệp và nhánh vẫn còn"
          aria-label={`Xoá ${title}`}
          onClick={() => onForget(group.id, task.jobId)}
        >
          <Icon name="close" />
        </button>
      )}
      {onDrop && state === 'wait' && (
        <button
          type="button"
          className="cv-task-forget"
          title="Bỏ việc đang chờ này, chưa ai làm nó"
          aria-label={`Bỏ ${title}`}
          onClick={() => onDrop(group.id, task.jobId)}
        >
          <Icon name="close" />
        </button>
      )}
    </div>
  );
}

export function TaskPanel({ orchestras, onFind, onClose, onForget, onDrop }: Props) {
  const groups = useMemo(() => taskGroups(orchestras), [orchestras]);
  const [chosen, setChosen] = useState('');
  // The one that was chosen may have nothing left to show.
  const tab = groups.some((group) => group.id === chosen) ? chosen : '';
  const shown = groups.filter((group) => tab === '' || group.id === tab);
  const order = shown.flatMap((one) => one.tasks.map((task) => `${one.id}:${task.jobId}`)).join();
  const list = useGlide(order);
  return (
    <aside className="cv-tasks" aria-label="Danh sách việc">
      <header>
        <h2>Việc</h2>
        <button
          type="button"
          title="Đóng danh sách việc"
          aria-label="Đóng danh sách việc"
          onClick={onClose}
        >
          <Icon name="close" />
        </button>
      </header>
      {groups.length > 1 && (
        <div className="cv-tasks-tabs" role="group" aria-label="Lọc theo orchestra">
          {[{ id: '', name: 'Tất cả' }, ...groups].map(({ id, name }) => (
            <button key={id} type="button" aria-pressed={tab === id} onClick={() => setChosen(id)}>
              {name}
            </button>
          ))}
        </div>
      )}
      <div className="cv-tasks-list" ref={list}>
        {shown.length === 0 && <p>Chưa có việc nào. Giao việc cho một orchestra để bắt đầu.</p>}
        {shown.map((group) => (
          <section
            key={group.id}
            aria-label={group.name}
            style={
              {
                '--face-hue': sessionFaceHue(group.id),
                '--done': `${(group.done / group.total) * 100}%`,
              } as CSSProperties
            }
          >
            <h3>
              <span>{group.name}</span>
              <i aria-hidden="true" />
              <span aria-label={`Xong ${group.done} trên ${group.total} việc`}>
                {group.done}/{group.total}
              </span>
              {onForget && group.tasks.some(isOver) && (
                <button
                  type="button"
                  title="Xoá việc đã qua khỏi danh sách, tệp và nhánh vẫn còn"
                  aria-label={`Xoá ${group.tasks.filter(isOver).length} việc đã qua của ${group.name}`}
                  onClick={() => onForget(group.id)}
                >
                  <Icon name="trash" />
                </button>
              )}
            </h3>
            {group.tasks.map((task) => (
              <Row key={task.jobId} {...{ task, group, onFind, onForget, onDrop }} />
            ))}
          </section>
        ))}
      </div>
    </aside>
  );
}
