import { memo, useCallback, useLayoutEffect, useMemo, useReducer, useRef, useState } from 'react';

import type { JobState, Orchestra, OrchestraJob } from '../../../core/src/orchestra.js';
import { Ask } from './Ask.js';
import { Avatar } from './Avatar.js';
import { camera as cameraReducer, START } from './camera.js';
import type { PanelTarget } from './hooks.js';
import { type Layout, layoutJobs, NARROW_STAGE, SAY_SPACE, type Wrap } from './layout.js';
import { Surface } from './Surface.js';
import { folderName, info, isBroken, JOB_WORD, jobLabel } from './view.js';

type Report = (id: string, height: number) => void;

/** Tells the layout how tall an element is, before paint and whenever it changes by itself. */
function useHeight(id: string, report: Report) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => report(id, ref.current!.offsetHeight));
  useLayoutEffect(() => {
    const element = ref.current!;
    const observer = new ResizeObserver(() => report(id, element.offsetHeight));
    observer.observe(element);
    return () => observer.disconnect();
  }, [id, report]);
  return ref;
}

interface NodeProps {
  orchestraId: string;
  job: OrchestraJob;
  x: number;
  y: number;
  far: boolean;
  selected: boolean;
  report: Report;
  onOpen: (target: PanelTarget) => void;
}

const Node = memo(function Node(props: NodeProps) {
  const { orchestraId, job, x, y, far, selected, report, onOpen } = props;
  const ref = useHeight(job.id, report);
  const lines =
    job.state === 'wait'
      ? []
      : job.tail.slice(job.state === 'run' || job.state === 'ask' ? -3 : -1);
  return (
    <div
      ref={ref}
      className={`node ${job.state}${selected ? ' sel' : ''}`}
      style={{ left: x, top: y }}
    >
      <button
        type="button"
        className="hd"
        aria-label={`${job.title}, ${JOB_WORD[job.state]}`}
        onClick={() => onOpen({ id: orchestraId, jobId: job.id })}
      >
        <i className="st" />
        <span>{job.title}</span>
      </button>
      {!far && (lines.length > 0 || isBroken(job.state)) && (
        <div className="tx">
          {isBroken(job.state) && <b>{jobLabel(job.state)}</b>}
          {lines.map((line, i) => (
            <div key={i}>{line}</div>
          ))}
        </div>
      )}
      {job.ask && <Ask key={job.ask.id} orchestraId={orchestraId} ask={job.ask} />}
    </div>
  );
});

interface LeadProps {
  orchestra: Orchestra;
  x: number;
  y: number;
  /** One of several conductors, instead of the head of its jobs. */
  small?: boolean;
  report?: Report;
  onPress: (id: string) => void;
}

const LEAD = '';
const ignore = () => {};

const Lead = memo(function Lead({ orchestra: o, x, y, small, report, onPress }: LeadProps) {
  const ref = useHeight(LEAD, report ?? ignore);
  return (
    <div className="lead" ref={ref} style={{ left: x, top: y }}>
      <button type="button" onClick={() => onPress(o.id)}>
        <Avatar look={o.look} />
        <strong>{o.name}</strong>
        <span>{small ? `${folderName(o.folder)} · ${info(o)}` : info(o)}</span>
        {!small && <em>Trò chuyện</em>}
      </button>
      {!small && o.ask && <Ask key={o.ask.id} orchestraId={o.id} ask={o.ask} />}
    </div>
  );
});

function Edges({ edges, jobs }: { edges: Layout['edges']; jobs: OrchestraJob[] }) {
  const states = new Map<string, JobState>(jobs.map((job) => [job.id, job.state]));
  return (
    <svg className="edges" aria-hidden="true">
      {edges.map((edge) => (
        <path key={`${edge.from ?? ''}>${edge.to}`} className={states.get(edge.to)} d={edge.d} />
      ))}
    </svg>
  );
}

interface CanvasProps {
  orchestra: Orchestra;
  selected?: PanelTarget;
  onOpen: (target: PanelTarget) => void;
}

/** One conductor, its jobs and what follows what. */
export const Canvas = memo(function Canvas({ orchestra, selected, onOpen }: CanvasProps) {
  const [camera, move] = useReducer(cameraReducer, START);
  const [heights, setHeights] = useState<ReadonlyMap<string, number>>(new Map());
  const report = useCallback<Report>((id, height) => {
    setHeights((all) => (all.get(id) === height ? all : new Map(all).set(id, height)));
  }, []);
  const talk = useCallback((id: string) => onOpen({ id }), [onOpen]);

  const wrap = useRef<Wrap | null>(null);
  const { size, held, far } = camera;
  const { jobs } = orchestra;
  const layout = useMemo(() => {
    const leadHeight = heights.get(LEAD) ?? 0;
    return layoutJobs({
      jobs,
      heights,
      leadHeight,
      stage: size,
      wrap: wrap.current,
      holdWrap: held,
    });
  }, [jobs, heights, size, held]);
  useLayoutEffect(() => {
    wrap.current = layout.wrap;
  }, [layout]);

  return (
    <Surface camera={camera} move={move} box={layout} reserved={SAY_SPACE} list>
      <Edges edges={layout.edges} jobs={jobs} />
      <Lead orchestra={orchestra} {...layout.lead} report={report} onPress={talk} />
      {jobs.map((job) => {
        const { x, y } = layout.nodes.get(job.id)!;
        return (
          <Node
            key={job.id}
            orchestraId={orchestra.id}
            job={job}
            x={x}
            y={y}
            far={far}
            selected={selected?.id === orchestra.id && selected.jobId === job.id}
            report={report}
            onOpen={onOpen}
          />
        );
      })}
    </Surface>
  );
});

const LEAD_STEP = { x: 250, y: 210 };
const LEAD_GAP = 40;

interface OverviewProps {
  orchestras: Orchestra[];
  onPick: (id: string) => void;
}

/** Every conductor, without its jobs. */
export function Overview({ orchestras, onPick }: OverviewProps) {
  const [camera, move] = useReducer(cameraReducer, START);
  const across = camera.size.width < NARROW_STAGE ? 2 : Math.min(4, orchestras.length);
  const box = {
    width: across * LEAD_STEP.x - LEAD_GAP,
    height: Math.ceil(orchestras.length / across) * LEAD_STEP.y - LEAD_GAP,
  };
  return (
    <Surface camera={camera} move={move} box={box} reserved={0} list={false}>
      {orchestras.map((o, i) => (
        <Lead
          key={o.id}
          orchestra={o}
          small
          x={(i % across) * LEAD_STEP.x}
          y={Math.floor(i / across) * LEAD_STEP.y}
          onPress={onPick}
        />
      ))}
    </Surface>
  );
}
