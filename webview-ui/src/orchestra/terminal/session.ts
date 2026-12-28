import type { OrchestraTerminal } from '../../../../core/src/orchestra.js';
import { TERMINAL_INPUT_CHUNK_MAX_BYTES } from '../../constants.js';
import type { OrchestraClient, Result } from '../client.js';

interface Size {
  cols: number;
  rows: number;
}

/**
 * The shell that runs for the conductor, or for one job of it, else a new one; nothing for a tab
 * that was left (`gone`).
 */
export async function findOrStart(
  client: OrchestraClient,
  id: string,
  { cols, rows }: Size,
  gone: () => boolean,
  jobId?: string,
): Promise<Result<OrchestraTerminal | undefined>> {
  const listed = await client.request('terminal.list', { id, jobId });
  if (!listed.ok) return listed;
  const running = listed.data.terminals.at(-1);
  if (running || gone()) return { ok: true, data: running };
  return client.request('terminal.start', { id, jobId, cols, rows });
}

/** The conductor's own Claude Code; it is never started from here. */
export async function findScreen(
  client: OrchestraClient,
  id: string,
): Promise<Result<OrchestraTerminal>> {
  const listed = await client.request('terminal.list', { id, screen: true });
  if (!listed.ok) return listed;
  const running = listed.data.terminals.at(-1);
  return running ? { ok: true, data: running } : { ok: false, message: 'Claude Code vừa đóng' };
}

/** What one frame may carry, not cut inside a character. */
function firstPart(text: string): string {
  const part = text.slice(0, TERMINAL_INPUT_CHUNK_MAX_BYTES);
  const last = part.charCodeAt(part.length - 1);
  const firstHalf = last >= 0xd800 && last <= 0xdbff;
  return firstHalf ? part.slice(0, -1) : part;
}

/**
 * Sends keystrokes in order, one request at a time; what is typed meanwhile goes together. After a
 * failure the rest is dropped: half a command must not run later.
 */
export function typist(send: (data: string) => Promise<{ ok: boolean }>) {
  let waiting = '';
  let busy = false;
  const run = async () => {
    busy = true;
    while (waiting) {
      const part = firstPart(waiting);
      waiting = waiting.slice(part.length);
      if (!(await send(part)).ok) waiting = '';
    }
    busy = false;
  };
  return (data: string) => {
    waiting += data;
    if (!busy) void run();
  };
}
