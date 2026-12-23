/**
 * Colour and icon for each tone and reason. The tree and its legend read the
 * same maps, so a word, an icon and a colour always mean the same thing in both places.
 */

import type { IconName } from '../iconNames.js';
import type { NodeTone, ReasonTone } from './ledgerHealth.js';

export const TONE_ICON: Readonly<Record<NodeTone, IconName>> = {
  ok: 'check',
  attention: 'alert-triangle',
  conflict: 'x-circle',
  merged: 'archive',
};

/** Text colour of a reason line; `info` stays neutral so it is not read as a problem. */
export const TONE_TEXT: Readonly<Record<ReasonTone, string>> = {
  ok: 'text-status-success',
  attention: 'text-caution',
  conflict: 'text-danger',
  merged: 'text-idle',
  info: 'text-text-secondary',
};

export const TONE_BADGE: Readonly<Record<NodeTone, string>> = {
  ok: 'bg-status-success/15 text-status-success',
  attention: 'bg-caution/15 text-caution',
  conflict: 'bg-danger/15 text-danger',
  merged: 'bg-idle/15 text-idle',
};

export const TONE_STROKE: Readonly<Record<NodeTone, string>> = {
  ok: 'stroke-status-success',
  attention: 'stroke-caution',
  conflict: 'stroke-danger',
  merged: 'stroke-idle',
};

export const TONE_FILL: Readonly<Record<NodeTone, string>> = {
  ok: 'fill-status-success',
  attention: 'fill-caution',
  conflict: 'fill-danger',
  merged: 'fill-idle',
};
