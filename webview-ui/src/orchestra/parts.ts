/** What the features of `features.ts` take in the page, loaded on first use. */
import { type ComponentType, lazy } from 'react';

import { FEATURES, type FeatureSlots, type Load } from './features.js';

export type PlainSlot = Exclude<keyof FeatureSlots, 'conductorTab' | 'jobTab'>;
export type PropsOf<K extends PlainSlot> =
  NonNullable<FeatureSlots[K]> extends Load<infer P> ? P : never;

function parts<K extends PlainSlot>(slot: K): ComponentType<PropsOf<K>>[] {
  return Object.values(FEATURES).flatMap((feature) => {
    const load = feature[slot] as Load<PropsOf<K>> | undefined;
    return load ? [lazy(load)] : [];
  });
}

export const PARTS: { [K in PlainSlot]: ComponentType<PropsOf<K>>[] } = {
  titleBar: parts('titleBar'),
  createForm: parts('createForm'),
  folder: parts('folder'),
  messageBox: parts('messageBox'),
  allView: parts('allView'),
  search: parts('search'),
};

export const hasSlot = (slot: PlainSlot) => PARTS[slot].length > 0;

function tabs<K extends 'conductorTab' | 'jobTab'>(slot: K) {
  type Props = NonNullable<FeatureSlots[K]> extends { load: Load<infer P> } ? P : never;
  return Object.values(FEATURES).flatMap((feature) => {
    const tab = feature[slot] as { label: string; load: Load<Props> } | undefined;
    return tab ? [{ label: tab.label, Body: lazy(tab.load) as ComponentType<Props> }] : [];
  });
}

export const CONDUCTOR_TABS = tabs('conductorTab');
export const JOB_TABS = tabs('jobTab');
