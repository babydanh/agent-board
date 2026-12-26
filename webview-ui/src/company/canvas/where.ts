/** Where new work runs: the app's pick, this computer, the cloud, or one machine. */
interface Where {
  value: string;
  label: string;
}

/** The switched-on machines, and the saved one even when it has since been switched off. */
export function savedOrOn(
  slots: readonly { machine: string; on: boolean }[],
  saved: string | undefined,
): Where[] {
  const named = slots.filter((slot) => slot.machine !== '' && (slot.on || slot.machine === saved));
  return named.map(({ machine, on }) => ({
    value: machine,
    label: on ? machine : `${machine} (đang tắt)`,
  }));
}

export const whereOptions = (machines: readonly Where[]) => [
  { value: '', label: 'Tự chia' },
  { value: 'home', label: 'Máy nhà' },
  { value: 'cloud', label: 'Cloud' },
  ...machines,
];
