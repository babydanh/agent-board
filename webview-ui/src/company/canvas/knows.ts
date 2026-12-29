/** knows: how a worker is called: its name, and what it knows. Pure. */

import type { Orchestra } from '../../../../core/src/orchestra.js';

export interface Called {
  /** What tells it from the others. */
  main: string;
  /** Beside it: what it knows, or its name when that says nothing. */
  aside?: string;
}

/** The name of a kind of agent, with or without a number: it says nothing of this one. */
const SAYS_NOTHING = /^(general[- ]purpose|(sub-?)?agent|worker|thợ|explore|plan)(\s+\d+)?$/iu;

export function calledOf({
  name,
  role,
  knows = '',
}: Pick<Orchestra, 'name' | 'role' | 'knows'>): Called {
  const label = knows.replace(/\s+/g, ' ').trim();
  if (role !== 'worker' || !label || label.toLowerCase() === name.toLowerCase())
    return { main: name };
  return SAYS_NOTHING.test(name.trim())
    ? { main: label, aside: name }
    : { main: name, aside: label };
}

/** What a crew knows, in one line; those of whom it is not known are left out. */
export const crewKnows = (crew: readonly Called[]): string =>
  crew
    .flatMap(({ main, aside }) => {
      if (aside === undefined) return [];
      return SAYS_NOTHING.test(aside) ? [main] : [`${main}: ${aside}`];
    })
    .join(' · ');
