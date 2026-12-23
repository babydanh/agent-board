/** Where the features of `features.ts` show in the page. */
import { Component, type ComponentType, type ReactNode, Suspense } from 'react';

import { PARTS, type PlainSlot, type PropsOf } from './parts.js';

/** A part that cannot load or draw is left out; the page stays. */
class Quiet extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  render() {
    return this.state.failed ? null : this.props.children;
  }
}

export function Part({ children }: { children: ReactNode }) {
  return (
    <Quiet>
      <Suspense fallback={null}>{children}</Suspense>
    </Quiet>
  );
}

export function Slot<K extends PlainSlot>({ name, props }: { name: K; props: PropsOf<K> }) {
  const all = PARTS[name] as ComponentType<object>[];
  return all.map((Body, i) => (
    <Part key={i}>
      <Body {...(props as object)} />
    </Part>
  ));
}
