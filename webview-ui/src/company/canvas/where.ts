/** Where new work runs: the app's pick, this computer, the cloud, or one machine. */
export const whereOptions = (machines: readonly string[]) => [
  { value: '', label: 'Tự chia' },
  { value: 'home', label: 'Máy nhà' },
  { value: 'cloud', label: 'Cloud' },
  ...machines.map((machine) => ({ value: machine, label: machine })),
];
