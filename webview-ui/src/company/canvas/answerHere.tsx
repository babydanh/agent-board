/** A waiting question, answered in place; a question asked twice gets the one answer twice. */

import { Ask } from '../../orchestra/Ask.js';
import { type Need } from './needs.js';

export const answerHere = (item: Need) => (
  <Ask
    orchestraId={item.orchestraId}
    ask={item.ask}
    twins={item.also?.map((twin) => ({ orchestraId: twin.orchestraId, askId: twin.ask.id }))}
  />
);
