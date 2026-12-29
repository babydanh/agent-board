/** Where work runs: a cloud with the name of the machine, or a screen for this computer. */

import { Icon } from '../components/Icon.js';
import { HOME_NAME } from './machines.js';

export function Place({ machine }: { machine: string | undefined }) {
  const words =
    machine === undefined ? `Chạy ở ${HOME_NAME.toLowerCase()}` : `Chạy trên cloud, ${machine}`;
  return (
    <span className="cv-place" data-cloud={machine !== undefined} title={words}>
      <Icon name={machine === undefined ? 'monitor' : 'cloud'} />
      {machine !== undefined && <i>{machine}</i>}
      <span className="sr-only">{words}</span>
    </span>
  );
}
