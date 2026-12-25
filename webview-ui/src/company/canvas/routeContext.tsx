/**
 * The machines and their switches, asked for once and read by every place that shows them. While
 * something reads them, the server follows the parts that run elsewhere.
 */

import { type ReactNode, useRef, useState } from 'react';

import type { OrchestraLimits, OrchestraMachineSlot } from '../../../../core/src/orchestra.js';
import type { OrchestraClient } from '../../orchestra/client.js';
import { ClientContext, useTopic } from '../../orchestra/hooks.js';
import { RouteContext } from './route.js';

function Ask({ client, children }: { client: OrchestraClient; children: ReactNode }) {
  const { data, trouble, set } = useTopic('route', {});
  const [failed, setFailed] = useState('');
  const slots = data?.machines ?? [];
  const limits = data && { freeGb: data.freeGb, conductors: data.conductors };
  const latest = useRef(slots);
  latest.current = slots;
  const say = (result: { ok: boolean; message?: string }) =>
    setFailed(result.ok ? '' : (result.message ?? ''));
  // Shown at once: the server pushes only every so often, and the next press builds on this one.
  const flip = (slot: OrchestraMachineSlot) => {
    const withSlot = (list: readonly OrchestraMachineSlot[], put: OrchestraMachineSlot) =>
      list.map((one) => (one.machine === put.machine ? put : one));
    const old = latest.current.find((one) => one.machine === slot.machine) ?? slot;
    latest.current = withSlot(latest.current, slot);
    if (data) set({ ...data, machines: latest.current as OrchestraMachineSlot[] });
    void client.request('route.switch', slot).then((result) => {
      // Only the refused one goes back: a later press on another stays.
      if (!result.ok && data) set({ ...data, machines: withSlot(latest.current, old) });
      say(result);
    });
  };
  const setMode = (mode: string) => {
    const was = data?.mode ?? '';
    if (data) set({ ...data, machines: [...latest.current], mode });
    void client.request('route.mode', { mode }).then((result) => {
      if (!result.ok && data) set({ ...data, machines: [...latest.current], mode: was });
      say(result);
    });
  };
  const keep = (next: OrchestraLimits) => {
    if (data) set({ ...data, ...next });
    void client.request('route.limits', next).then((result) => {
      if (!result.ok && data) set(data);
      say(result);
    });
  };
  const move = (id: string, jobId: string, machine: string) =>
    void client.request('route.move', { id, jobId, machine }).then(say);
  return (
    <RouteContext
      value={{
        slots,
        mode: data?.mode ?? '',
        flip,
        setMode,
        ...(limits ? { limits } : {}),
        keep,
        move,
        trouble: failed || trouble || '',
      }}
    >
      {children}
    </RouteContext>
  );
}

/** Without a client to ask (a read-only link), nothing is known of the machines. */
export function RouteProvider(props: { client: OrchestraClient | null; children: ReactNode }) {
  const { client, children } = props;
  if (client === null) return <>{children}</>;
  return (
    <ClientContext value={client}>
      <Ask client={client}>{children}</Ask>
    </ClientContext>
  );
}
