/**
 * UsageCard: a usage panel, the kit's group with an optional note beside its title.
 */

import type { ReactNode } from 'react';

import { Group } from '../ui.js';

interface UsageCardProps {
  title: string;
  aside?: ReactNode;
  children: ReactNode;
}

export function UsageCard({ title, aside, children }: UsageCardProps) {
  return (
    <Group
      title={title}
      {...(aside === undefined ? {} : { actions: <span className="ui-count">{aside}</span> })}
    >
      {children}
    </Group>
  );
}
