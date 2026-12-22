/**
 * usageWindow: the usage page's day windows. A window of N days starts at local midnight N-1 days
 * before today, so "7 ngày" is today plus the six days before it, as the reader counts days.
 */

/** Local midnight `days - 1` days before the local day of `nowMs`. */
export function windowStartMs(days: number, nowMs: number): number {
  const now = new Date(nowMs);
  return new Date(now.getFullYear(), now.getMonth(), now.getDate() - (days - 1)).getTime();
}

/** The local calendar day of an instant as `YYYY-MM-DD`; sorts as text in time order. */
export function localDayKey(ms: number): string {
  const at = new Date(ms);
  const month = String(at.getMonth() + 1).padStart(2, '0');
  const day = String(at.getDate()).padStart(2, '0');
  return `${at.getFullYear()}-${month}-${day}`;
}

/** Local midnight of the day an instant falls on. */
export function localDayStartMs(ms: number): number {
  return windowStartMs(1, ms);
}
