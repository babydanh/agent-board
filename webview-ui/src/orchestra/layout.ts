import type { OrchestraJob } from '../../../core/src/orchestra.js';

export const NODE_WIDTH = 264;
export const NARROW_STAGE = 640;
export const ZOOM_MIN = 0.35;
/** Room kept free at the bottom of the stage for the message box. */
export const SAY_SPACE = 82;

const LEAD_WIDTH = 210;
/** Where the first edges leave the conductor: beside its face. */
const LEAD_PORT = { x: 172, y: 61 };
const FIRST_COLUMN = 280;
const COLUMN_STEP = 344;
const ROW_GAP = 22;
const BAND_GAP = 44;
const GUTTER = 28;
const FIT_MARGIN = 56;
const FIT_MAX = 1.1;
/** One long picture is kept while it still fits at this zoom; below it, columns wrap. */
const WRAP_BELOW = 0.6;
const UNWRAP_ABOVE = 0.8;
const KEEP_WRAP = 0.85;
const HEAD_HEIGHT = 44;

export interface Size {
  width: number;
  height: number;
}
export interface Point {
  x: number;
  y: number;
}
/** At most `rows` jobs in a column and `perBand` columns side by side. */
export interface Wrap {
  rows: number;
  perBand: number;
}
export interface Layout extends Size {
  lead: Point;
  nodes: Map<string, Point>;
  edges: { from?: string; to: string; d: string }[];
  /** `null` while nothing had to wrap. */
  wrap: Wrap | null;
}
interface Input {
  jobs: OrchestraJob[];
  heights: ReadonlyMap<string, number>;
  leadHeight: number;
  stage: Size;
  /** The wrap now on screen, kept while it is nearly as good, so jobs do not jump about. */
  wrap?: Wrap | null;
  /** The user has moved the canvas: new heights must not rearrange it under them. */
  holdWrap?: boolean;
}

export function fitZoom(box: Size, stage: Size, reserved = SAY_SPACE, least = ZOOM_MIN): number {
  const zoom = Math.min(
    FIT_MAX,
    (stage.width - FIT_MARGIN) / box.width,
    (stage.height - reserved - FIT_MARGIN) / box.height,
  );
  return Math.max(least, zoom);
}

/** Jobs by how many others they follow, in start order. Unknown and circular links count as none. */
function byDepth(jobs: OrchestraJob[]): OrchestraJob[][] {
  const known = new Map(jobs.map((job) => [job.id, job]));
  const depths = new Map<string, number>();
  const depth = (job: OrchestraJob): number => {
    const done = depths.get(job.id);
    if (done !== undefined) return done;
    depths.set(job.id, 0);
    const before = job.after.map((id) => known.get(id)).filter((j) => j !== undefined);
    const own = Math.max(0, ...before.map((j) => depth(j) + 1));
    depths.set(job.id, own);
    return own;
  };
  const groups: OrchestraJob[][] = [];
  for (const job of jobs) (groups[depth(job)] ??= []).push(job);
  return groups.filter(Boolean);
}

const chunks = <T>(list: T[], size: number): T[][] =>
  Array.from({ length: Math.ceil(list.length / size) }, (_, i) =>
    list.slice(i * size, (i + 1) * size),
  );

const stackHeight = (heights: number[], gap: number) =>
  heights.reduce((sum, h) => sum + h + gap, -gap);

/** Columns of jobs with their heights, for one wrap. */
function arrange(groups: OrchestraJob[][], wrap: Wrap, input: Input) {
  const heightOf = (job: OrchestraJob) => input.heights.get(job.id) ?? HEAD_HEIGHT;
  const columns = groups
    .flatMap((group) => chunks(group, wrap.rows))
    .map((jobs) => ({ jobs, height: stackHeight(jobs.map(heightOf), ROW_GAP) }));
  const bands = chunks(columns, wrap.perBand);
  const bandHeights = bands.map((band, i) =>
    Math.max(i === 0 ? input.leadHeight : 0, ...band.map((column) => column.height)),
  );
  const across = Math.min(wrap.perBand, columns.length);
  // Edges to a lower band turn round in a gutter right of the last column.
  const turn = bands.length > 1 ? BAND_GAP : 0;
  const width = across ? FIRST_COLUMN + (across - 1) * COLUMN_STEP + NODE_WIDTH + turn : LEAD_WIDTH;
  const height = bands.length ? stackHeight(bandHeights, BAND_GAP) : input.leadHeight;
  return { bands, bandHeights, width, height, heightOf };
}

function chooseWrap(groups: OrchestraJob[][], input: Input): Wrap | null {
  const score = (wrap: Wrap) => {
    const box = arrange(groups, wrap, input);
    return Math.min(
      (input.stage.width - FIT_MARGIN) / box.width,
      (input.stage.height - SAY_SPACE - FIT_MARGIN) / box.height,
    );
  };
  const rowsMax = Math.max(1, ...groups.map((group) => group.length));
  const flat = score({ rows: rowsMax, perBand: Math.max(1, groups.length) });
  if (flat >= (input.wrap ? UNWRAP_ABOVE : WRAP_BELOW)) return null;

  let best = { wrap: null as Wrap | null, score: flat };
  for (let rows = rowsMax; rows >= 1; rows--) {
    const columns = groups.reduce((sum, group) => sum + Math.ceil(group.length / rows), 0);
    for (let perBand = columns; perBand >= 1; perBand--) {
      const next = score({ rows, perBand });
      if (next > best.score) best = { wrap: { rows, perBand }, score: next };
    }
  }
  if (input.wrap && score(input.wrap) >= KEEP_WRAP * best.score) return input.wrap;
  return best.wrap;
}

/** A line through `points` with rounded corners. */
function route(points: Point[]): string {
  let d = `M${points[0].x} ${points[0].y}`;
  for (let i = 1; i < points.length - 1; i++) {
    const [a, corner, b] = [points[i - 1], points[i], points[i + 1]];
    const before = Math.hypot(corner.x - a.x, corner.y - a.y) || 1;
    const after = Math.hypot(b.x - corner.x, b.y - corner.y) || 1;
    const r = Math.min(10, before / 2, after / 2);
    const toward = (p: Point, length: number) =>
      `${corner.x + ((p.x - corner.x) * r) / length} ${corner.y + ((p.y - corner.y) * r) / length}`;
    d += `L${toward(a, before)}Q${corner.x} ${corner.y} ${toward(b, after)}`;
  }
  const end = points[points.length - 1];
  return `${d}L${end.x} ${end.y}`;
}

function curve(a: Point, b: Point): string {
  const middle = (a.x + b.x) / 2;
  return `M${a.x} ${a.y}C${middle} ${a.y} ${middle} ${b.y} ${b.x} ${b.y}`;
}

/** A place on the canvas: `column` counts from the conductor at -1. */
interface Spot extends Point {
  band: number;
  column: number;
  height: number;
}

function edgesOf(jobs: OrchestraJob[], spots: Map<string, Spot>, lead: Point, below: number[]) {
  const start = { x: lead.x + LEAD_PORT.x, y: lead.y + LEAD_PORT.y };
  const link = (from: Spot | undefined, to: Spot): string => {
    const a = from ? { x: from.x + NODE_WIDTH, y: from.y + from.height / 2 } : start;
    const b = { x: to.x, y: to.y + to.height / 2 };
    const band = from?.band ?? 0;
    if (band === to.band && (from?.column ?? -1) + 1 === to.column) return curve(a, b);
    // Not neighbours: go round the other jobs, through the gaps between columns and bands.
    const turn = from ? a.x + GUTTER : FIRST_COLUMN - GUTTER;
    return route([
      a,
      { x: turn, y: a.y },
      { x: turn, y: below[band] },
      { x: b.x - GUTTER, y: below[band] },
      { x: b.x - GUTTER, y: b.y },
      b,
    ]);
  };
  return jobs.flatMap((job) => {
    const to = spots.get(job.id)!;
    const from = job.after.filter((id) => spots.has(id) && id !== job.id);
    if (from.length === 0) return [{ to: job.id, d: link(undefined, to) }];
    return from.map((id) => ({ from: id, to: job.id, d: link(spots.get(id), to) }));
  });
}

/** A phone: one list under the conductor, no edges. */
function narrowLayout(groups: OrchestraJob[][], input: Input): Layout {
  const nodes = new Map<string, Point>();
  let y = input.leadHeight + ROW_GAP;
  for (const job of groups.flat()) {
    nodes.set(job.id, { x: 0, y });
    y += (input.heights.get(job.id) ?? HEAD_HEIGHT) + ROW_GAP;
  }
  const lead = { x: (NODE_WIDTH - LEAD_WIDTH) / 2, y: 0 };
  return { lead, nodes, edges: [], wrap: null, width: NODE_WIDTH, height: y - ROW_GAP };
}

export function layoutJobs(input: Input): Layout {
  const groups = byDepth(input.jobs);
  if (input.stage.width < NARROW_STAGE) return narrowLayout(groups, input);

  const wrap = input.holdWrap ? (input.wrap ?? null) : chooseWrap(groups, input);
  const flat = { rows: Math.max(1, input.jobs.length), perBand: Math.max(1, input.jobs.length) };
  const { bands, bandHeights, width, height, heightOf } = arrange(groups, wrap ?? flat, input);
  const spots = new Map<string, Spot>();
  const below: number[] = [];
  let top = 0;
  bands.forEach((band, bandIndex) => {
    band.forEach((column, columnIndex) => {
      let y = top + (bandHeights[bandIndex] - column.height) / 2;
      for (const job of column.jobs) {
        const x = FIRST_COLUMN + columnIndex * COLUMN_STEP;
        spots.set(job.id, { x, y, band: bandIndex, column: columnIndex, height: heightOf(job) });
        y += heightOf(job) + ROW_GAP;
      }
    });
    top += bandHeights[bandIndex] + BAND_GAP;
    below.push(top - BAND_GAP / 2);
  });
  const lead = { x: 0, y: ((bandHeights[0] ?? input.leadHeight) - input.leadHeight) / 2 };
  const nodes = new Map([...spots].map(([id, { x, y }]) => [id, { x, y }]));
  return { lead, nodes, edges: edgesOf(input.jobs, spots, lead, below), wrap, width, height };
}
