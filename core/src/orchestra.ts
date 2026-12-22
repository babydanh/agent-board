/** Wire types of the Orchestra socket (`/ws/orchestra`). Mirrored by `rust/crates/pa-orchestra`; samples in `contract/orchestra`. */

export type OrchestraState = 'idle' | 'running' | 'asking' | 'error' | 'signed_out';
export type JobState = 'wait' | 'run' | 'ask' | 'done' | 'failed' | 'stopped';

export interface OrchestraAsk {
  id: string;
  kind: 'question' | 'permission';
  text: string;
  /** What a permission request would run or touch. */
  detail?: string;
  options: { value: string; label: string; hint?: string }[];
  multi: boolean;
}

export interface OrchestraJob {
  id: string;
  title: string;
  /** Ids of the jobs this one follows. */
  after: string[];
  state: JobState;
  /** The newest lines, at most three. */
  tail: string[];
  ask?: OrchestraAsk;
  startedAt?: number;
  endedAt?: number;
}

export type OrchestraChatItem =
  | { id: string; at: number; kind: 'user' | 'text' | 'error'; text: string }
  | { id: string; at: number; kind: 'job'; jobId: string };

export interface Orchestra {
  id: string;
  name: string;
  folder: string;
  /** Index into the page's palette and faces; stable for the conductor's life. */
  look: number;
  state: OrchestraState;
  error?: string;
  /** A question from the conductor itself; a subagent's question is on its job. */
  ask?: OrchestraAsk;
  /** Jobs of the current turn and any still active, in start order. */
  jobs: OrchestraJob[];
  chat: OrchestraChatItem[];
}

export interface OrchestraLogLine {
  seq: number;
  at: number;
  kind: 'tool' | 'text' | 'result' | 'user';
  text: string;
}

export type OrchestraServerMessage =
  | { type: 'snapshot'; orchestras: Orchestra[] }
  | { type: 'update'; orchestra: Orchestra }
  | { type: 'removed'; id: string }
  /** `reset` replaces the shown lines; otherwise append by `seq`. */
  | { type: 'log'; id: string; jobId: string; reset: boolean; lines: OrchestraLogLine[] }
  | { type: 'ack'; commandId: string }
  | { type: 'refused'; commandId: string; message: string };

export type OrchestraClientMessage = { commandId: string } & (
  | { type: 'create'; name: string; folder: string }
  | { type: 'rename'; id: string; name: string }
  | { type: 'remove'; id: string }
  /** With `jobId` the conductor is told the message is about that job. */
  | { type: 'send'; id: string; text: string; jobId?: string }
  | { type: 'answer'; id: string; askId: string; values: string[] }
  | { type: 'stop'; id: string }
  | { type: 'openLog'; id: string; jobId: string }
  | { type: 'closeLog'; id: string; jobId: string }
);
