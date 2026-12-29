/** The one line that stands for all workers of a lead that have nothing to do. */

import { Icon } from '../components/Icon.js';
import type { Box } from './canvasLayout.js';
import { type Called, crewKnows } from './knows.js';

export function RestRow({
  crew,
  open,
  lead,
  box,
  onPress,
}: {
  crew: readonly Called[];
  open: boolean;
  lead: string;
  box: Box;
  onPress: () => void;
}) {
  const knows = open ? '' : crewKnows(crew);
  return (
    <button
      type="button"
      className="cv-idle"
      aria-expanded={open}
      title={[`${open ? 'Gập' : 'Hiện'} thợ rảnh của ${lead}`, knows].filter(Boolean).join('\n')}
      style={{ left: box.x, top: box.y, width: box.width, height: box.height }}
      onClick={onPress}
    >
      <Icon name={open ? 'chevron-up' : 'chevron-down'} />
      <span className="cv-idle-count">{crew.length} thợ rảnh</span>
      {knows && <span className="cv-knows">{knows}</span>}
    </button>
  );
}
