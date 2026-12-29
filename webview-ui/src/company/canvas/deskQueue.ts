/**
 * The desk: everything that waits for the user in one queue. Its order, what a key means and what
 * one press sends; nothing here draws.
 */

import type { Orchestra, OrchestraDeskItem } from '../../../../core/src/orchestra.js';
import type { CommandResult, OrchestraClient } from '../../orchestra/client.js';
import { relativeTimeVi } from '../agentSidebarView.js';
import { asSuggested, pushesOf, sameAsked } from './needs.js';
import type { PlanChoices } from './planRows.js';

export interface DeskEntry extends OrchestraDeskItem {
  /** The conductor marked it as a plain choice. */
  plain?: boolean;
  /** Not asked by a program: the branches this job may push once the user agrees. */
  push?: { jobId: string; branch: string };
  /** Others who asked the very same thing: one answer goes to all of them. */
  also?: DeskEntry[];
}

/** A project at a time, the project that waits longest first; what was put off comes last. */
function inOrder(entries: readonly DeskEntry[]): DeskEntry[] {
  const oldest = new Map<string, number>();
  for (const { project, since, later } of entries)
    if (!later) oldest.set(project, Math.min(since, oldest.get(project) ?? Infinity));
  const first = (one: DeskEntry) => (one.later ? Infinity : (oldest.get(one.project) ?? 0));
  return [...entries].sort((a, b) => {
    if (first(a) !== first(b)) return first(a) < first(b) ? -1 : 1;
    // Two projects that began to wait in the same moment still stay apart.
    return (a.later ? 0 : a.project.localeCompare(b.project)) || a.since - b.since;
  });
}

/** What the server lists and the branches that wait to be pushed, in the order they are shown. */
export function deskEntries(
  items: readonly OrchestraDeskItem[],
  conductors: readonly Orchestra[],
): DeskEntry[] {
  const listed = items.map((item): DeskEntry => {
    const owner = conductors.find((one) => one.id === item.owner);
    const ask = item.jobId ? owner?.jobs.find((job) => job.id === item.jobId)?.ask : owner?.ask;
    return ask?.plain && ask.text === item.text ? { ...item, plain: true } : item;
  });
  return inOrder([...listed, ...pushesOf(conductors)]);
}

export function deskGroups(entries: readonly DeskEntry[]): { title: string; items: DeskEntry[] }[] {
  const groups = new Map<string, DeskEntry[]>();
  for (const one of entries) {
    const title = one.later ? 'Để sau' : one.project;
    groups.set(title, [...(groups.get(title) ?? []), one]);
  }
  return [...groups].map(([title, items]) => ({ title, items }));
}

/** What waits for the user; one asked back waits for the asker. */
export const deskCount = (entries: readonly DeskEntry[]): number =>
  entries.filter((one) => !one.askedBack).length;

/** The one after `id`, round to the start, among those that are `left`. */
export function nextOf(
  items: readonly DeskEntry[],
  id: string | undefined,
  left: readonly DeskEntry[] = items,
): string | undefined {
  const at = items.findIndex((one) => one.id === id);
  const round = [...items.slice(at + 1), ...items.slice(0, Math.max(at, 0))];
  return round.find((one) => left.some((other) => other.id === one.id))?.id;
}

interface Pressed {
  key: string;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  repeat: boolean;
  target: Field;
}

interface Field {
  tagName: string;
  type?: string;
}

/** A field that takes the keys itself. */
export const isTypedIn = ({ tagName, type = '' }: Field): boolean =>
  ['TEXTAREA', 'SELECT'].includes(tagName) ||
  (tagName === 'INPUT' && !['radio', 'checkbox'].includes(type));

/** What a key does to the shown item; nothing while a field is typed in. */
export function keyChoice(
  event: Pressed,
  item: DeskEntry,
): { choose: string } | { send: true } | undefined {
  const { key, target } = event;
  if (event.altKey || event.ctrlKey || event.metaKey || event.repeat) return undefined;
  if (item.kind === 'plan' || isTypedIn(target)) return undefined;
  // Enter on a button or a link presses that one.
  if (key === 'Enter') return /^(BUTTON|A)$/.test(target.tagName) ? undefined : { send: true };
  const option = /^[1-9]$/.test(key) ? item.options[Number(key) - 1] : undefined;
  return option && { choose: option.value };
}

const PAGES = '/orchestra-page/';
const VIEWS = '/orchestra-view/';

/** The address of a program's page, or nothing when it leads anywhere else. */
export function pageHref(url: string): string | undefined {
  if (!url.startsWith(PAGES)) return undefined;
  // Read the way a browser would: '..', '%2e' and '\' are resolved before it is looked at.
  const base = 'http://desk.invalid';
  const read = new URL(url, base);
  if (read.origin !== base || !read.pathname.startsWith(PAGES)) return undefined;
  return read.pathname + read.search + read.hash;
}

/** The same page for a tab of its own, where the server puts it into a frame too. */
export const aloneHref = (href: string): string => VIEWS + href.slice(PAGES.length);

const fileOf = ({ page }: OrchestraDeskItem) => page?.url.split('/').at(-1);

const KINDS: Record<DeskEntry['kind'], string> = {
  question: 'Câu hỏi',
  permission: 'Xin phép',
  plan: 'Kế hoạch',
  choice: 'Chọn hướng',
  page: 'Trang xem',
};

/** Who asks, with those who asked the same. */
export const whoOf = ({ who, also = [] }: DeskEntry) =>
  [who, ...also.map((twin) => twin.who)].join(', ');

/** For how long it waits; empty for an unknown start. */
export const sinceOf = ({ since }: DeskEntry, now: number): string =>
  (since > 0 && relativeTimeVi(new Date(since).toISOString(), now)) || '';

/** What it is and for how long it waits. */
export const metaOf = (entry: DeskEntry, now: number): string =>
  [KINDS[entry.kind], sinceOf(entry, now)].filter(Boolean).join(' · ');

/** What the user has chosen and typed for one item, kept until it is answered. */
export interface Draft {
  chosen: readonly string[];
  /** The own words count as a choice. */
  other: boolean;
  own: string;
  /** The question back, while its field is open. */
  back?: string;
  busy: boolean;
  error: string;
}

/** How long a key is not taken for an item that came by itself. */
const UNREAD_MS = 700;

export const EMPTY_DRAFT: Draft = { chosen: [], other: false, own: '', busy: false, error: '' };

const isBlank = ({ chosen, own, back }: Draft) => chosen.length === 0 && !own && !back;

const LOST = 'Mục bạn đang gõ không còn chờ nữa. Bấm vào một mục để dùng phím tiếp.';
const JOINED = 'Câu bạn đang gõ đã gộp với câu giống nó. Bấm vào đây để dùng phím tiếp.';

/** Own words are taken by what is asked, not by what is allowed. */
export const takesWords = (entry: DeskEntry) =>
  entry.kind !== 'permission' && entry.kind !== 'plan';

export function valuesOf(entry: DeskEntry, draft: Draft): string[] {
  const own = draft.other && takesWords(entry) ? draft.own.trim() : '';
  if (draft.other && !entry.multi) return own ? [own] : [];
  // The asker may have changed the choices meanwhile.
  const known = entry.options.map((option) => option.value);
  return [...draft.chosen.filter((value) => known.includes(value)), ...(own ? [own] : [])];
}

export interface Suggested {
  entry: DeskEntry;
  value: string;
}

export interface DeskState {
  /** The queue as it is shown, a question asked twice once. */
  entries: readonly DeskEntry[];
  shown?: string;
  drafts: Readonly<Record<string, Draft>>;
  /** Why no key counts until the user picks something; empty when they do. */
  held: string;
  /** How many of the suggested answers did not get through. */
  unsent: number;
}

/**
 * What is shown and typed at the desk. It outlives the page, so turning the page into a column
 * loses nothing, and every draft belongs to one item, so no words reach another.
 */
export class Desk {
  /** When an item took the place of another by itself. */
  private replaced = -Infinity;
  /** Why the item before went, if not by the user. */
  private gone = '';
  /** What was chosen for a plan, by its id, for as long as it waits. */
  private readonly plans = new Map<string, PlanChoices>();
  readonly client: OrchestraClient;
  private state: DeskState = { entries: [], drafts: {}, held: '', unsent: 0 };
  private items: readonly OrchestraDeskItem[] = [];
  private all: readonly DeskEntry[] = [];
  /** Answered, but still in the last list the server sent. */
  private answered: readonly string[] = [];
  /** Every page the server ever listed; nothing before the first list. */
  private seen?: Set<string>;
  /** Goes up each time a page came that the user is to see at once. */
  private fresh = 0;
  private readonly listeners = new Set<() => void>();

  constructor(client: OrchestraClient) {
    this.client = client;
  }

  readonly getState = (): DeskState => this.state;
  readonly getEntries = (): readonly DeskEntry[] => this.state.entries;
  readonly getCount = (): number => deskCount(this.state.entries);
  /** Who waits, as one text: it changes only with them, so the canvas is not drawn for less. */
  readonly getAsked = (): string =>
    JSON.stringify(
      this.state.entries
        .filter((one) => !one.askedBack)
        .map(({ id, owner, jobId }) => [id, owner, jobId]),
    );
  readonly getShown = (): string | undefined => this.state.shown;
  readonly getFresh = (): number => this.fresh;
  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  /** `loaded` is false until the server's first list has come. */
  push(items: readonly OrchestraDeskItem[], conductors: readonly Orchestra[], loaded = true): void {
    this.all = deskEntries(items, conductors);
    // A new list is the server's word; a branch is not in it and stays away until it is gone.
    this.answered = this.answered.filter((id) =>
      this.all.some((one) => one.id === id && (one.push || items === this.items)),
    );
    this.items = items;
    for (const id of this.plans.keys())
      if (!this.all.some((one) => one.planId === id)) this.plans.delete(id);
    this.refresh(loaded ? this.newPage(items) : {});
  }

  /** Puts a page that has just come before the user, unless they are writing an answer. */
  private newPage(items: readonly OrchestraDeskItem[]): Partial<DeskState> {
    const pages = items.filter((one) => one.kind === 'page');
    const { seen } = this;
    this.seen = new Set([...(seen ?? []), ...pages.map((one) => one.id)]);
    const fresh = seen && pages.filter((one) => !seen.has(one.id)).at(-1);
    const shown = this.entry;
    if (!fresh || (shown && !isBlank(this.draftOf(shown.id)))) return {};
    // A conductor passes on what its worker made: it is open already.
    if (shown?.page && fileOf(shown) === fileOf(fresh) && shown.project === fresh.project)
      return {};
    this.fresh += 1;
    return { shown: fresh.id };
  }

  /** Draws the queue anew; when the shown item is gone, the one after it takes its place. */
  private refresh(over: Partial<DeskState>): void {
    const before = this.state.entries;
    const next = { ...this.state, ...over };
    const entries = sameAsked(this.all.filter((one) => !this.answered.includes(one.id)));
    const has = (id: string | undefined) => entries.some((one) => one.id === id);
    // One with an equal one now, it is still the one looked at.
    const joined = entries.find((one) => one.also?.some((twin) => twin.id === next.shown))?.id;
    const shown = has(next.shown)
      ? next.shown
      : (joined ?? nextOf(before, next.shown, entries) ?? entries[0]?.id);
    const old = next.shown === undefined ? undefined : next.drafts[next.shown];
    const all = { ...next.drafts };
    if (joined !== undefined && old && isBlank(all[joined] ?? EMPTY_DRAFT))
      all[joined] = { ...old, busy: false };
    const drafts = Object.fromEntries(Object.entries(all).filter(([id]) => has(id)));
    if (has(shown) && next.shown !== undefined && shown !== next.shown) this.replaced = Date.now();
    if (shown !== this.state.shown) {
      const was = next.shown;
      const own = was === undefined || was === shown || old?.busy || this.answered.includes(was);
      this.gone = own ? '' : joined === undefined ? LOST : JOINED;
    }
    this.state = { ...next, entries, shown, drafts };
    for (const listener of this.listeners) listener();
  }

  private get entry(): DeskEntry | undefined {
    return this.state.entries.find((one) => one.id === this.state.shown);
  }

  private draftOf(id: string): Draft {
    return this.state.drafts[id] ?? EMPTY_DRAFT;
  }

  private put(id: string, over: Partial<Draft>): void {
    this.refresh({
      drafts: { ...this.state.drafts, [id]: { ...this.draftOf(id), ...over } },
    });
  }

  /** Too new to have been read: a key on its way was meant for the one before. */
  isUnread(now = Date.now()): boolean {
    return this.state.held !== '' || now - this.replaced < UNREAD_MS;
  }

  /** The item went while it was typed in: no key counts until the user picks something. */
  hold(): void {
    if (this.gone) this.refresh({ held: this.gone });
  }

  /** The user is at what is shown now. */
  release(): void {
    this.gone = '';
    if (this.state.held) this.refresh({ held: '' });
  }

  planOf(id: string): PlanChoices | undefined {
    return this.plans.get(id);
  }

  keepPlan(id: string, choices: PlanChoices): void {
    this.plans.set(id, choices);
  }

  show(id: string): void {
    this.replaced = -Infinity;
    this.release();
    this.refresh({ shown: id, unsent: 0 });
  }

  /** What is on its way does not change any more. */
  edit(over: Partial<Draft>): void {
    this.release();
    const { entry } = this;
    if (entry && !this.draftOf(entry.id).busy) this.put(entry.id, over);
  }

  choose(value: string): void {
    const { entry } = this;
    if (!entry) return;
    const { chosen } = this.draftOf(entry.id);
    if (!entry.multi) return this.edit({ chosen: [value], other: false });
    const without = chosen.filter((one) => one !== value);
    this.edit({ chosen: without.length < chosen.length ? without : [...chosen, value] });
  }

  /** One request for each who asked; whoever is refused keeps the draft, with the reason. */
  private async run(
    entry: DeskEntry,
    call: (one: DeskEntry) => Promise<CommandResult>,
  ): Promise<string[]> {
    if (this.draftOf(entry.id).busy) return [];
    this.put(entry.id, { busy: true, error: '' });
    const ones = [entry, ...(entry.also ?? [])];
    const results = await Promise.all(ones.map(call));
    const draft = this.draftOf(entry.id);
    const drafts: Record<string, Draft> = {
      ...this.state.drafts,
      [entry.id]: { ...draft, busy: false },
    };
    const done: string[] = [];
    results.forEach((result, at) => {
      const { id } = ones[at];
      if (result.ok) done.push(id);
      else drafts[id] = { ...draft, busy: false, error: result.message };
    });
    // Drafts of twins are not shown yet, so they are set aside until the queue is drawn anew.
    this.state = { ...this.state, drafts };
    return done;
  }

  /** Whether it got through to all who asked. */
  private async answer(entry: DeskEntry, values: string[]): Promise<boolean> {
    const done = await this.run(entry, (one) => this.submit(one, values));
    if (done.length === 0) {
      this.refresh({});
      return false;
    }
    this.answered = [...this.answered, ...done];
    // Of a question asked twice, the one that was refused stays in sight.
    const left = entry.also?.find((one) => !done.includes(one.id))?.id;
    const here = this.state.shown === entry.id && done.includes(entry.id);
    this.refresh(here && left !== undefined ? { shown: left } : {});
    return left === undefined && done.includes(entry.id);
  }

  private submit({ id, owner, push }: DeskEntry, values: string[]): Promise<CommandResult> {
    if (!push) return this.client.request('desk.answer', { id, values });
    const at = { id: owner, jobId: push.jobId };
    return values[0] === 'allow'
      ? this.client.request('route.allow', { ...at, branch: push.branch })
      : this.client.send({ type: 'stop', ...at });
  }

  async send(): Promise<void> {
    const { entry } = this;
    if (!entry) return;
    const values = valuesOf(entry, this.draftOf(entry.id));
    if (values.length > 0) await this.answer(entry, values);
  }

  async askBack(): Promise<void> {
    const { entry } = this;
    const text = entry && this.draftOf(entry.id).back?.trim();
    if (!entry || !text) return;
    const done = await this.run(entry, ({ id }) => this.client.request('desk.back', { id, text }));
    if (done.includes(entry.id)) this.put(entry.id, { back: undefined });
    else this.refresh({});
  }

  async putOff(on: boolean): Promise<void> {
    const { entry } = this;
    if (!entry) return;
    // Read before the server moves it to the end.
    const { entries } = this.state;
    const done = await this.run(entry, ({ id }) => this.client.request('desk.later', { id, on }));
    const leaves = on && done.includes(entry.id) && this.state.shown === entry.id;
    this.refresh(leaves ? { shown: nextOf(entries, entry.id) ?? entry.id } : {});
  }

  /** The answers the app may give for the user, to be read before they are sent. */
  suggested(): Suggested[] {
    return this.state.entries.flatMap((entry) => {
      const value = entry.later || entry.askedBack ? undefined : asSuggested(entry);
      return value === undefined ? [] : [{ entry, value }];
    });
  }

  async sendSuggested(answers: readonly Suggested[]): Promise<void> {
    this.refresh({ unsent: 0 });
    // One on its way already is not sent again.
    const free = answers.filter(({ entry }) => !this.draftOf(entry.id).busy);
    const went = await Promise.all(free.map(({ entry, value }) => this.answer(entry, [value])));
    this.refresh({ unsent: went.filter((ok) => !ok).length });
  }
}
