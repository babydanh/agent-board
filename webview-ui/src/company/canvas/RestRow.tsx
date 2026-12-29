/** The one line that stands for all workers of a lead that have nothing to do. */

import { Icon } from '../components/Icon.js';
import type { Box } from './canvasLayout.js';

export function RestRow({
  count,
  open,
  lead,
  box,
  onPress,
}: {
  count: number;
  open: boolean;
  lead: string;
  box: Box;
  onPress: () => void;
}) {
  return (
    <button
      type="button"
      className="cv-rest"
      aria-expanded={open}
      title={`${open ? 'Gập' : 'Hiện'} thợ rảnh của ${lead}`}
      style={{ left: box.x, top: box.y, width: box.width, height: box.height }}
      onClick={onPress}
    >
      <Icon name={open ? 'chevron-up' : 'chevron-down'} />
      {count} thợ rảnh
    </button>
  );
}
