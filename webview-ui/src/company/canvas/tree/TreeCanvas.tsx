/** The tree drawn: wood and leaves in SVG, the names over it at their own size. */

import type { CSSProperties, KeyboardEvent } from 'react';

import type { OrchestraTreeBranch, OrchestraTreeFile } from '../../../../../core/src/orchestra.js';
import { sessionFaceHue } from '../../projects/projectTreeView.js';
import {
  heading,
  type Leaf,
  type Limb,
  onCurve,
  rootCurves,
  shownNames,
  type Size,
  type Tree,
  type TreeView,
  trunkX,
} from './treeGeometry.js';

interface Props {
  tree: Tree;
  size: Size;
  view: TreeView;
  /** A branch that steps back: not what is searched or filtered for. */
  dim: (branch: OrchestraTreeBranch) => boolean;
  onBranch: (branch: OrchestraTreeBranch) => void;
  onFile: (branch: OrchestraTreeBranch, file: OrchestraTreeFile) => void;
}

const STEPS = 22;

/** A curve as an outline that thins from `from` to `to`. */
function taper(c: Limb['c'], from: number, to: number): string {
  const sides: [string[], string[]] = [[], []];
  for (let i = 0; i <= STEPS; i += 1) {
    const t = i / STEPS;
    const [x, y] = onCurve(c, t);
    const angle = heading(c, t);
    const half = (from + (to - from) * t) / 2;
    sides[0].push(`${x - Math.sin(angle) * half} ${y + Math.cos(angle) * half}`);
    sides[1].unshift(`${x + Math.sin(angle) * half} ${y - Math.cos(angle) * half}`);
  }
  return `M${[...sides[0], ...sides[1]].join('L')}Z`;
}

/** A piece of the trunk from `from` up to its top, swaying as `trunkX` says. */
function trunk(from: number, top: number, foot: number, head: number): string {
  const sides: [string[], string[]] = [[], []];
  for (let i = 0; i <= STEPS; i += 1) {
    const t = i / STEPS;
    const y = from + (top - from) * t;
    const half = (foot + (head - foot) * t) / 2;
    sides[0].push(`${trunkX(y) - half} ${y}`);
    sides[1].unshift(`${trunkX(y) + half} ${y}`);
  }
  return `M${[...sides[0], ...sides[1]].join('L')}Z`;
}

const press = (run: () => void) => (event: KeyboardEvent) => {
  if (event.key !== 'Enter' && event.key !== ' ') return;
  event.preventDefault();
  run();
};

const leafLabel = ({ file }: Leaf) =>
  `${file.path}, +${file.added} −${file.removed}${file.uncommitted ? ', chưa commit' : ''}`;

function LeafShape({ leaf, onFile }: { leaf: Leaf; onFile: Props['onFile'] }) {
  const length = leaf.size * 2.05;
  const bulge = leaf.size * 0.97;
  const mid = length * 0.45;
  const open = () => onFile(leaf.branch, leaf.file);
  return (
    <path
      className={`leaf ${leaf.kind}`}
      d={`M0 0Q${mid} ${bulge} ${length} 0Q${mid} ${-bulge} 0 0Z`}
      transform={`translate(${leaf.x} ${leaf.y}) rotate(${(leaf.angle * 180) / Math.PI})`}
      role="button"
      tabIndex={-1}
      aria-label={leafLabel(leaf)}
      onClick={open}
      onKeyDown={press(open)}
    >
      <title>{leafLabel(leaf)}</title>
    </path>
  );
}

/** How wide the house is drawn below, in its own units. */
const HOUSE = 30;
/** Farther away than this a house is a speck over its branch, so none is drawn. */
const HOUSES_FROM = 0.27;

function House({ limb, z }: { limb: Limb; z: number }) {
  const { x, y, lit } = limb.house!;
  // As large on the screen as the mock-up's: it shrinks slower than the tree.
  const size = Math.min(40, Math.max(11, HOUSE * z ** 0.75));
  return (
    <g
      className="house"
      data-lit={lit}
      transform={`translate(${x} ${y}) scale(${size / HOUSE / z})`}
    >
      <path className="string" d="M-6 0V19M6 0V19" />
      {lit && <circle className="glow" cy={32} r={34} fill="url(#cv-lamp)" />}
      <rect x={-11} y={22} width={23} height={21} rx={3} />
      <path className="roof" d="M-17 25L0 12L17 25Z" />
      <circle className="hole" cy={33} r={5} />
    </g>
  );
}

const added = (branch: OrchestraTreeBranch) => branch.files.reduce((sum, f) => sum + f.added, 0);

/** A branch's name at the end of its limb, at the same size however far the view is. */
function Name({
  limb,
  at,
  dim,
  written,
  onBranch,
}: {
  limb: Limb;
  at: { left: number; top: number };
  dim: boolean;
  /** Without room, only the face stands; the words are still its name. */
  written: boolean;
  onBranch: Props['onBranch'];
}) {
  const { branch } = limb;
  const files = branch.files.length + branch.more;
  return (
    <button
      type="button"
      className="cv-limb"
      data-side={limb.side < 0 ? 'left' : 'right'}
      data-dim={dim}
      data-work={limb.who !== undefined}
      data-written={written}
      style={{ ...at, '--face-hue': limb.hue } as CSSProperties}
      title={branch.worktree ?? branch.name}
      onClick={() => onBranch(branch)}
    >
      <span className="face" aria-hidden="true" />
      <span className="words">
        <b>{branch.name}</b>
        <small>
          {branch.merged ? 'đã gộp' : `${files} file`}{' '}
          {limb.who === undefined ? (
            <em>+{added(branch)}</em>
          ) : (
            <i style={{ '--who-hue': sessionFaceHue(limb.who) } as CSSProperties}>{limb.who}</i>
          )}
        </small>
      </span>
    </button>
  );
}

export function TreeCanvas({ tree, size, view, dim, onBranch, onFile }: Props) {
  const { width, height } = size;
  const box = `${view.x - width / 2 / view.z} ${view.y - height / 2 / view.z} ${width / view.z} ${height / view.z}`;
  const at = (x: number, y: number) => ({
    left: (x - view.x) * view.z + width / 2,
    top: (y - view.y) * view.z + height / 2,
  });
  const foot = Math.min(34, Math.max(18, 16 + tree.limbs.length * 0.7));
  const written = shownNames(tree, view, width);
  const faded = new Set(tree.limbs.filter((l) => dim(l.branch)).map((l) => l.branch.name));
  const stem = tree.limbs.find((limb) => limb.cont);
  const base = trunkX(tree.mainY);
  // As large on the screen as the mock-up's, however far the view is.
  const dot = Math.min(12 / view.z, Math.max(10, 6 / view.z));
  return (
    <>
      <svg width={width} height={height} viewBox={box} className="cv-tree-wood">
        <defs>
          <radialGradient id="cv-lamp">
            <stop offset="0" className="lamp" stopOpacity="0.45" />
            <stop offset="1" className="lamp" stopOpacity="0" />
          </radialGradient>
          <linearGradient id="cv-trunk" x1="0" y1="1" x2="0" y2="0">
            <stop offset="0" className="foot" />
            <stop offset="1" className="head" />
          </linearGradient>
          {/* The stem goes on from the trunk's colour into its branch's own. */}
          {stem && (
            <linearGradient
              id="cv-stem"
              x1="0"
              y1="1"
              x2="0"
              y2="0"
              style={{ '--face-hue': stem.hue } as CSSProperties}
            >
              <stop offset="0" className="fork" />
              <stop offset="1" className="tip" />
            </linearGradient>
          )}
          <radialGradient id="cv-ground">
            <stop offset="0" className="lit" />
            <stop offset="1" className="out" />
          </radialGradient>
        </defs>
        <ellipse cx={0} cy={0} rx={420} ry={67} fill="url(#cv-ground)" />
        {rootCurves(tree.merged).map((c, i) => (
          <path key={i} className="root" d={taper(c, 10, 1)} />
        ))}
        {tree.limbs.map(
          (limb) =>
            !limb.cont && (
              <path
                key={limb.branch.name}
                className="limb"
                data-dim={faded.has(limb.branch.name)}
                style={{ '--face-hue': limb.hue } as CSSProperties}
                d={taper(limb.c, limb.width * 1.7, limb.width * 0.42)}
              />
            ),
        )}
        <path fill="url(#cv-trunk)" d={trunk(6, tree.mainY, foot, stem ? foot * 0.62 : 7)} />
        {stem && (
          <path
            fill="url(#cv-stem)"
            data-dim={faded.has(stem.branch.name)}
            d={trunk(tree.mainY, tree.trunkTop, foot * 0.6, 7)}
          />
        )}
        {tree.twigs.map((twig, i) => (
          <path
            key={i}
            className="twig"
            data-dim={faded.has(twig.branch)}
            style={{ '--face-hue': twig.hue } as CSSProperties}
            d={twig.d}
          />
        ))}
        {tree.leaves.map((leaf) => (
          <g key={`${leaf.branch.name}\n${leaf.file.path}`} data-dim={faded.has(leaf.branch.name)}>
            <LeafShape leaf={leaf} onFile={onFile} />
          </g>
        ))}
        {view.z > HOUSES_FROM &&
          tree.limbs.map(
            (limb) => limb.house && <House key={limb.branch.name} limb={limb} z={view.z} />,
          )}
        <circle className="base-glow" cx={base} cy={tree.mainY} r={2 * dot} />
        <circle className="base" cx={base} cy={tree.mainY} r={dot} />
      </svg>
      <span className="cv-base" style={at(base + 14, tree.mainY)}>
        {tree.base}
      </span>
      {tree.limbs.map((limb) => (
        <Name
          key={limb.branch.name}
          limb={limb}
          at={at(limb.tip.x, limb.tip.y)}
          dim={faded.has(limb.branch.name)}
          written={written.has(limb.branch.name)}
          onBranch={onBranch}
        />
      ))}
    </>
  );
}
