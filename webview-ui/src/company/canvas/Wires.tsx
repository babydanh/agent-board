/**
 * Wires: the wires of one group. Those of the tile the pointer or the keyboard is on stand out and
 * the others step back; only this draws again for it, never the tiles.
 */

import { type CSSProperties, useSyncExternalStore } from 'react';

import type { WireState } from './canvasWires.js';
import type { Lit } from './lit.js';

export interface DrawnWire {
  from: string;
  to: string;
  path: string;
  state: WireState;
  hue: number;
  /** From a project to what stands in it. */
  project: boolean;
}

/** `still`: something is dragged, and no wire is lifted. */
export function Wires({
  wires,
  lit,
  still,
}: {
  wires: readonly DrawnWire[];
  lit: Lit;
  still: boolean;
}) {
  const key = useSyncExternalStore(lit.subscribe, lit.get, lit.get);
  const isLit = ({ from, to }: DrawnWire) => !still && key !== null && (from === key || to === key);
  // What is drawn later lies on top.
  const rank = (wire: DrawnWire) =>
    isLit(wire) ? 2 : wire.state === 'run' || wire.state === 'ask' ? 1 : 0;
  const sorted = [...wires].sort((a, b) => rank(a) - rank(b));
  return (
    <svg className="cv-edges" data-lit={wires.some(isLit)}>
      {sorted.map((wire) => (
        <g
          key={`${wire.from}>${wire.to}`}
          className="cv-wire"
          data-state={wire.state}
          data-project={wire.project}
          data-lit={isLit(wire)}
          style={{ '--face-hue': wire.hue } as CSSProperties}
        >
          <path data-wire={wire.to} data-from={wire.from} d={wire.path} className="cv-edge" />
        </g>
      ))}
    </svg>
  );
}
