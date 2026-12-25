/** What the page knows of the machines; routeContext.tsx asks for it. */

import { createContext, useContext } from 'react';

import type { OrchestraLimits, OrchestraMachineSlot } from '../../../../core/src/orchestra.js';

export interface Route {
  slots: readonly OrchestraMachineSlot[];
  /** Where new work runs: "", "home" or "cloud". */
  mode: string;
  flip: (slot: OrchestraMachineSlot) => void;
  setMode: (mode: string) => void;
  /** `undefined` until the machines answered. */
  limits?: OrchestraLimits;
  keep: (limits: OrchestraLimits) => void;
  move: (id: string, jobId: string, machine: string) => void;
  /** Why the last press was refused, or why the machines are not known. */
  trouble: string;
}

export const RouteContext = createContext<Route | null>(null);
export const useRoute = () => useContext(RouteContext);
