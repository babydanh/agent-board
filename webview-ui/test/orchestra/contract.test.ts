import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { describe, expect, it } from 'vitest';

import type { OrchestraRequests, OrchestraTopics } from '../../../core/src/orchestra.js';

const folder = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  '../../../contract/orchestra/features',
);

// The compiler keeps these lists complete: a name missing here, or one too many, does not build.
const REQUESTS: Record<keyof OrchestraRequests, true> = {
  'changes.diff': true,
  'usage.refresh': true,
  'engines.list': true,
  'accounts.list': true,
  'tools.list': true,
  'tools.choose': true,
  'accounts.choose': true,
  'terminal.list': true,
  'terminal.start': true,
  'terminal.input': true,
  'terminal.resize': true,
  'terminal.end': true,
  'sessions.list': true,
  'sessions.read': true,
  'sessions.take': true,
  'sessions.open': true,
  'sessions.move': true,
  'history.search': true,
  'history.read': true,
  'machines.plan': true,
  'machines.give': true,
  'library.list': true,
  'library.read': true,
  'voice.state': true,
  'voice.write': true,
  'share.start': true,
  'share.end': true,
  'trace.list': true,
  'trace.read': true,
  'desk.answer': true,
  'desk.back': true,
  'desk.later': true,
  'desktop.state': true,
  'desktop.pickFolder': true,
  'desktop.startWithSystem': true,
  'desktop.saveImage': true,
  'defaults.read': true,
  'defaults.write': true,
  'habit.ask': true,
  'habit.keep': true,
  'habit.drop': true,
  'routine.list': true,
  'routine.add': true,
  'routine.run': true,
  'routine.alone': true,
  'routine.remove': true,
  'notes.read': true,
  'notes.write': true,
  'tidy.list': true,
  'tidy.remove': true,
  'tidy.crew': true,
  'tidy.sessions': true,
  'tidy.sleep': true,
  'route.preview': true,
  'route.run': true,
  'route.settings': true,
  'route.switch': true,
  'route.limits': true,
  'route.allow': true,
  'route.move': true,
  'route.mode': true,
  'tree.graph': true,
  'route.ready': true,
  'route.kept': true,
  'tree.diff': true,
};
const TOPICS: Record<keyof OrchestraTopics, true> = {
  'changes.totals': true,
  changes: true,
  usage: true,
  terminal: true,
  machines: true,
  'machines.work': true,
  route: true,
  share: true,
  desk: true,
};

const samples = readdirSync(folder).map((name) => ({
  feature: path.basename(name, '.json'),
  ...(JSON.parse(readFileSync(path.join(folder, name), 'utf8')) as {
    requests: Record<string, unknown>;
    topics: Record<string, unknown>;
  }),
}));

describe('the contract of the features', () => {
  // The Rust side checks the content of every sample (pa-orchestra/tests/contract.rs).
  it('has one sample for every request and topic, in the file of its feature', () => {
    const names = (part: 'requests' | 'topics') =>
      samples.flatMap((sample) => Object.keys(sample[part])).sort();
    expect(names('requests')).toEqual(Object.keys(REQUESTS).sort());
    expect(names('topics')).toEqual(Object.keys(TOPICS).sort());
    for (const { feature, requests, topics } of samples) {
      const owned = [...Object.keys(requests), ...Object.keys(topics)];
      expect(owned.every((name) => name.split('.')[0] === feature)).toBe(true);
    }
  });
});
