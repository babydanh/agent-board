/**
 * InstaBox stops a machine of the free plan after 8 hours of running and refuses to start it until a cooldown ends:
 * `instabox: error machine_cooldown: machine is cooling down until 2026-11-02T09:36:51Z`. Until then no ssh can reach
 * it, so opening a terminal must say so instead of showing an ssh that ends at once.
 */
const COOLDOWN_UNTIL =
  /machine_cooldown\b[^\n]*?\buntil\s+(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z)/;

/** When the cooldown InstaBox reported in `output` ends, or null when the output is not a cooldown refusal. */
export function cooldownUntil(output: string): Date | null {
  const match = COOLDOWN_UNTIL.exec(output);
  if (!match) return null;
  const until = new Date(match[1]);
  return Number.isNaN(until.getTime()) ? null : until;
}

/** The reader's message for a machine resting until `until`, in the board's local time. */
export function cooldownReason(machine: string, until: Date): string {
  const time = until.toLocaleTimeString('vi-VN', {
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  });
  return `Máy ${machine} đang bị InstaBox cho nghỉ tới ${time} (gói miễn phí chạy liền tối đa 8 tiếng). Agent trên máy không mất gì; mở lại sau giờ đó.`;
}
