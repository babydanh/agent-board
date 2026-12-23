/**
 * canvasSame: what spares the canvas a redraw. Pure and DOM-free.
 */

import type { CompanyViewState } from '../companyState.js';

/** What changes often and never shows on the canvas: the message being typed, terminals, files, usage. */
const UNSEEN: ReadonlySet<string> = new Set<keyof CompanyViewState>([
  'prompt',
  'commandResults',
  'modelCatalog',
  'modelCatalogLoaded',
  'terminals',
  'artifacts',
  'fileListings',
  'fileContents',
  'selectedModel',
  'sessionInfos',
  'browserReaper',
  'ompSessions',
  'usageSlots',
  'squadLive',
]);

/** Whether the canvas looks the same for both states. */
export function sameCanvasState(a: CompanyViewState, b: CompanyViewState): boolean {
  const keys = new Set([...Object.keys(a), ...Object.keys(b)]) as Set<keyof CompanyViewState>;
  return [...keys].every((key) => UNSEEN.has(key) || Object.is(a[key], b[key]));
}

/** Whether two plain values (what a card is given) say the same thing. */
export function sameValue(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true;
  if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null) return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  const [left, right] = [Object.entries(a), Object.entries(b)];
  return (
    left.length === right.length &&
    left.every(([key, value]) => key in b && sameValue(value, (b as Record<string, unknown>)[key]))
  );
}
