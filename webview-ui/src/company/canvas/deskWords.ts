/**
 * deskWords: how an item of the desk is read and whose it looks like. A choice comes out of what a
 * conductor wrote, so its question and its choices stand in the text around them too.
 */

import type { Orchestra } from '../../../../core/src/orchestra.js';
import { sessionFaceHue, type SessionFaceShape } from '../projects/projectTreeView.js';
import { conductorItem, faceLook, peersOf } from './canvasModel.js';
import { type DeskEntry, whoOf } from './deskQueue.js';
import { partsOf, type RichPart } from './richLines.js';

const BEFORE = /^(?:#{1,6}\s+|[-*•]\s+|\d{1,2}\.\s+)/;
/** Half a mark, its other half cut off with the end of the line. A glob has a slash beside it. */
const HALF = /(?<![/\w])\*\*|\*\*(?![/\w])/g;
const SUGGESTED = /\s*\((?:đề xuất|recommended)\)\s*:?\s*/i;

const firstLine = (text: string) => text.trim().split('\n')[0];

/** The question without the marks of the text it stood in; a permission is shown as it is. */
export function titleParts({ kind, text }: Pick<DeskEntry, 'kind' | 'text'>): RichPart[] {
  if (kind === 'permission') return [{ text }];
  return partsOf(text.trim().replace(BEFORE, '')).map((part) =>
    part.tone === 'code' ? part : { ...part, text: part.text.replace(HALF, '') },
  );
}

/** The same in one line, for the queue. */
export const titleLine = ({ kind, text }: DeskEntry): string =>
  titleParts({ kind, text: firstLine(text) })
    .map((part) => part.text)
    .join('');

const bare = (text: string) => text.replace(/[^\p{L}\p{N}]/gu, '').toLowerCase();

/** What was said around a choice, without the question and the choices, which stand by themselves. */
export function contextOf({ kind, text, detail = '', options }: DeskEntry): string {
  if (kind !== 'choice') return detail;
  const shown = [bare(text), ...options.map((option) => bare(option.label))].filter(Boolean);
  return detail
    .split('\n')
    .filter((line) => !shown.includes(bare(line)))
    .join('\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

/** The project and who in it asks, each once. */
export const namesOf = (entry: DeskEntry): string =>
  [...new Set([entry.project, whoOf(entry)])].join(' › ');

export interface OptionWords {
  /** The letter it was offered under. */
  letter?: string;
  suggested: boolean;
  text: string;
}

export function optionWords(label: string): OptionWords {
  const [, letter, rest = label] = /^([A-Z])\.\s+(.+)$/s.exec(label) ?? [];
  const text = rest.replace(SUGGESTED, ' ').trim();
  return {
    ...(letter === undefined ? {} : { letter }),
    suggested: SUGGESTED.test(rest),
    text: text || rest,
  };
}

export interface DeskLook {
  hue: number;
  shape?: SessionFaceShape;
  variant?: 'head' | 'cloud';
}

/** The face and the colour the asker has on the canvas. */
export function lookOf({ owner }: DeskEntry, orchestras: readonly Orchestra[]): DeskLook {
  const one = orchestras.find(({ id }) => id === owner);
  if (one === undefined) return { hue: sessionFaceHue(owner) };
  const { face } = conductorItem(one, null);
  // A session beside a conductor of the same folder wears that one's colour on the canvas.
  const head = orchestras.find(({ role }) => role === 'lead');
  const under = orchestras.filter(
    (other) => other !== head && (other.parent ?? head?.id) === head?.id,
  );
  const peers = head === undefined ? [] : [...peersOf(under, orchestras)];
  const main = peers.find(([, beside]) => beside.includes(one))?.[0];
  return { hue: main === undefined ? face.hue : sessionFaceHue(main.id), ...faceLook(face) };
}
