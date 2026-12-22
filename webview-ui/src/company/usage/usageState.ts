/**
 * usageState: the usage page's data slots, and how replies and failures settle them.
 *
 * Each slot keeps the last good answer for one request kind. A request marks its slot loading under
 * the requestId it minted. The reply under that id clears the loading flag. A failed request keeps
 * the slot's data, so a refresh that fails never blanks the page.
 */

import type {
  UsageClaudeMessage,
  UsageHistoryMessage,
  UsageLimitsMessage,
  UsageStatsMessage,
} from '../../../../core/src/messages.js';

export type UsageHistoryDays = 1 | 7 | 30;
export type UsageStatsRange = UsageStatsMessage['range'];
export type UsageClaudeDays = UsageClaudeMessage['days'];

export interface UsageSlot<T> {
  data: T | null;
  /** The requestId of the request in flight, or null when none is. */
  requestId: string | null;
  loading: boolean;
  errorMessage: string | null;
}

export interface UsageState {
  limits: UsageSlot<UsageLimitsMessage>;
  history: Record<UsageHistoryDays, UsageSlot<UsageHistoryMessage>>;
  stats: Record<UsageStatsRange, UsageSlot<UsageStatsMessage>>;
  claude: Record<UsageClaudeDays, UsageSlot<UsageClaudeMessage>>;
}

/** The history windows the page offers, in the order it shows them. */
export const USAGE_HISTORY_DAYS: readonly UsageHistoryDays[] = [1, 7, 30];
/** The omp stats windows the overview offers, in the order it shows them. */
export const USAGE_STATS_RANGES: readonly UsageStatsRange[] = ['7d', '30d', 'all'];
/** The Claude Code windows the server answers for. */
export const USAGE_CLAUDE_DAYS: readonly UsageClaudeDays[] = [7, 30];

/** The Claude Code window shown beside an omp range. Claude Code keeps about 30 days, so `all` reads 30. */
export function claudeDaysFor(range: UsageStatsRange): UsageClaudeDays {
  return range === '7d' ? 7 : 30;
}

/** Shown when a refused request carries neither a message nor an error code. */
export const USAGE_FAILED_NOTICE = 'Không tải được dữ liệu sử dụng.';

/** The fields of a command outcome this module reads. A command handle carries them. */
export interface UsageOutcome {
  requestId: string;
  ok: boolean;
  errorCode?: string;
  message?: string;
}

function emptyUsageSlot<T>(): UsageSlot<T> {
  return { data: null, requestId: null, loading: false, errorMessage: null };
}

export function emptyUsageState(): UsageState {
  return {
    limits: emptyUsageSlot(),
    history: { 1: emptyUsageSlot(), 7: emptyUsageSlot(), 30: emptyUsageSlot() },
    stats: { '7d': emptyUsageSlot(), '30d': emptyUsageSlot(), all: emptyUsageSlot() },
    claude: { 7: emptyUsageSlot(), 30: emptyUsageSlot() },
  };
}

/** The slot waits on a request minted under `requestId`. Its data is kept until a reply lands. */
export function usageSlotStarted<T>(slot: UsageSlot<T>, requestId: string): UsageSlot<T> {
  return { ...slot, requestId, loading: true, errorMessage: null };
}

/** The request under `requestId` failed: the slot stops loading, shows the message, and keeps its data. A slot waiting on another request is returned unchanged. */
export function usageSlotFailed<T>(
  slot: UsageSlot<T>,
  requestId: string,
  message: string,
): UsageSlot<T> {
  if (slot.requestId !== requestId) return slot;
  return { ...slot, requestId: null, loading: false, errorMessage: message };
}

/** A request's send went out, or was refused. A refused send fails its slot at once, since no reply is coming. */
export function usageSlotSent<T>(slot: UsageSlot<T>, outcome: UsageOutcome): UsageSlot<T> {
  const started = usageSlotStarted(slot, outcome.requestId);
  if (outcome.ok) return started;
  const message = outcome.message ?? outcome.errorCode ?? USAGE_FAILED_NOTICE;
  return usageSlotFailed(started, outcome.requestId, message);
}

/** Whether a reply's generation time is at or after the held data's. An unreadable time never beats held data. */
function isNewerThan(generatedAt: string, held: string | undefined): boolean {
  if (held === undefined) return true;
  const incoming = Date.parse(generatedAt);
  const heldAt = Date.parse(held);
  if (!Number.isFinite(incoming)) return false;
  return !Number.isFinite(heldAt) || incoming >= heldAt;
}

/**
 * Settles one slot with a reply. A reply to the slot's open request always lands and clears the
 * loading flag. A reply to no open request lands only when it is the newest data the slot holds.
 */
function settleSlot<T extends { requestId: string; generatedAt: string }>(
  slot: UsageSlot<T>,
  reply: T,
): UsageSlot<T> {
  if (slot.requestId === reply.requestId) {
    return { data: reply, requestId: null, loading: false, errorMessage: null };
  }
  if (!isNewerThan(reply.generatedAt, slot.data?.generatedAt)) return slot;
  return { ...slot, data: reply, errorMessage: null };
}

/**
 * Settles the keyed slot a reply belongs to: the one waiting on its requestId, else the key the reply
 * names. A reply naming a key the page does not offer leaves the slots as they were.
 */
function settleKeyed<
  K extends string | number,
  T extends { requestId: string; generatedAt: string },
>(
  slots: Record<K, UsageSlot<T>>,
  keys: readonly K[],
  reply: T,
  named: unknown,
): Record<K, UsageSlot<T>> {
  const open = keys.find((key) => slots[key].requestId === reply.requestId);
  const key = open ?? keys.find((candidate) => candidate === named);
  if (key === undefined) return slots;
  return { ...slots, [key]: settleSlot(slots[key], reply) };
}

/** Fails the keyed slot waiting on `requestId`. Untouched slots, and an untouched record, keep their references. */
function failKeyed<K extends string | number, T>(
  slots: Record<K, UsageSlot<T>>,
  keys: readonly K[],
  requestId: string,
  message: string,
): Record<K, UsageSlot<T>> {
  return keys.reduce<Record<K, UsageSlot<T>>>((acc, key) => {
    const slot = usageSlotFailed(acc[key], requestId, message);
    return slot === acc[key] ? acc : { ...acc, [key]: slot };
  }, slots);
}

function holdsRequest<K extends string | number, T>(
  slots: Record<K, UsageSlot<T>>,
  keys: readonly K[],
  requestId: string,
): boolean {
  return keys.some((key) => slots[key].requestId === requestId);
}

/** Settles the slot a usage reply belongs to. A reply for a window the page does not offer is dropped. */
export function reduceUsageMessage(
  state: UsageState,
  message: UsageLimitsMessage | UsageHistoryMessage | UsageStatsMessage | UsageClaudeMessage,
): UsageState {
  switch (message.type) {
    case 'usageLimits':
      return { ...state, limits: settleSlot(state.limits, message) };
    case 'usageStats': {
      const stats = settleKeyed(state.stats, USAGE_STATS_RANGES, message, message.range);
      return stats === state.stats ? state : { ...state, stats };
    }
    case 'usageClaude': {
      const claude = settleKeyed(state.claude, USAGE_CLAUDE_DAYS, message, message.days);
      return claude === state.claude ? state : { ...state, claude };
    }
    case 'usageHistory': {
      const history = settleKeyed(state.history, USAGE_HISTORY_DAYS, message, message.days);
      return history === state.history ? state : { ...state, history };
    }
  }
}

/**
 * A refused command under a usage request's requestId fails that request's slot. Any other outcome,
 * including a refusal for a request the page does not hold open, returns the state unchanged.
 */
export function usageCommandFailed(state: UsageState, outcome: UsageOutcome): UsageState {
  if (outcome.ok) return state;
  const id = outcome.requestId;
  const open =
    state.limits.requestId === id ||
    holdsRequest(state.history, USAGE_HISTORY_DAYS, id) ||
    holdsRequest(state.stats, USAGE_STATS_RANGES, id) ||
    holdsRequest(state.claude, USAGE_CLAUDE_DAYS, id);
  if (!open) return state;
  const message = outcome.message ?? outcome.errorCode ?? USAGE_FAILED_NOTICE;
  return {
    limits: usageSlotFailed(state.limits, id, message),
    history: failKeyed(state.history, USAGE_HISTORY_DAYS, id, message),
    stats: failKeyed(state.stats, USAGE_STATS_RANGES, id, message),
    claude: failKeyed(state.claude, USAGE_CLAUDE_DAYS, id, message),
  };
}
