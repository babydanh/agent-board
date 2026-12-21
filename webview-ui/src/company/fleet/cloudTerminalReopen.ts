/** The close code the board's /terminal socket answers when it holds no terminal with that id (mirrors the server's WS_CLOSE_NO_SESSION). */
export const CLOUD_TERMINAL_GONE_CODE = 4004;
/**
 * ssh's exit code when the connection itself failed or was cut. The instabox gateway (ssh.instabox.sh) closes long
 * sessions from its side now and then while the machine keeps running (measured 02/11/2026: two attaches to `danh`,
 * one with ServerAliveInterval=20, both ended at 07:51:30 UTC after 68 minutes with "closed by remote host", 255;
 * no pause, start or other operation on the machine at that time). The trigger is not known yet.
 */
export const SSH_CONNECTION_LOST_EXIT = 255;
/** The wait before each automatic reconnect of one terminal, in order; after the last the reader gets "Nối lại". */
export const CLOUD_TERMINAL_RETRY_DELAYS_MS: readonly number[] = [0, 3_000, 10_000];
/**
 * A terminal that stayed up this long before it ended earns a full set of tries again. One that ended sooner is the
 * same failure repeating (a machine InstaBox is cooling down prints its refusal and ends at once), not a new drop.
 */
export const CLOUD_TERMINAL_STABLE_MS = 30_000;

/** How a terminal stopped: its board socket closed with a code, or the ssh behind it exited. */
export type CloudTerminalEnd =
  | { readonly kind: 'closed'; readonly code: number }
  | { readonly kind: 'exited'; readonly exitCode: number };

/** Tries used since each terminal id was last up for long. Kept outside the view: every reconnect mounts a new one. */
const triesUsed = new Map<number, number>();

/**
 * Whether attaching again can bring the session back. The board forgets a terminal when its ssh ends or the board
 * restarts, and the page then gets 4004 for the old id; ssh exits 255 when its connection was cut. tmux and the agent
 * keep running in both, so a new attach shows the same screen. A dropped board socket (1006) is the board's own
 * reconnect to handle; leaving tmux (0) or a tmux session that is gone (1) must stay closed.
 */
export function isRecoverableEnd(end: CloudTerminalEnd): boolean {
  return end.kind === 'closed'
    ? end.code === CLOUD_TERMINAL_GONE_CODE
    : end.exitCode === SSH_CONNECTION_LOST_EXIT;
}

/**
 * Plans the next automatic reconnect of `terminalId` after `end`, and spends a try on it: the wait before it, or null
 * when the end is not recoverable or the tries are used up (the reader then gets "Nối lại").
 * `liveForMs` is how long the terminal showed the session before it ended.
 */
export function planReconnect(
  terminalId: number,
  end: CloudTerminalEnd,
  liveForMs: number,
): number | null {
  if (!isRecoverableEnd(end)) return null;
  if (liveForMs >= CLOUD_TERMINAL_STABLE_MS) triesUsed.delete(terminalId);
  const used = triesUsed.get(terminalId) ?? 0;
  const wait = CLOUD_TERMINAL_RETRY_DELAYS_MS[used];
  if (wait === undefined) return null;
  triesUsed.set(terminalId, used + 1);
  return wait;
}

/** The reader asked to reconnect: the next drop gets the full set of tries again. */
export function resetReconnects(terminalId: number): void {
  triesUsed.delete(terminalId);
}
