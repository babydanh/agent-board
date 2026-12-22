/**
 * TC-COMPANY-FILES-01 (task 3.9, design §12b.8): Node and the Rust port
 * (`pa_domain::company::store`) read each other's `company/<sha256>/*` files.
 *
 * The fixtures live next to the Rust store (`rust/crates/pa-domain/src/company/store/fixtures/`):
 * `node-namespace/` is written here by Node's CompanyStore and read by the Rust tests;
 * `rust-namespace/` is written by the Rust tests (they re-commit Node's events and add one
 * artifact) and read here. Regenerate both with PA_REGEN_COMPANY_FIXTURES=1: first this file,
 * then `cargo test -p pa-domain company::store`.
 */
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { CompanyEvent, CompanyState } from '../../core/src/company.js';

let tempHome: string;
vi.mock('os', async () => {
  const actual = await vi.importActual<typeof os>('os');
  return { ...actual, homedir: () => tempHome };
});
const { CompanyStore } = await import('../src/company/companyStore.js');
const { applyCompanyEvent, createInitialCompanyState } =
  await import('../src/company/companyState.js');

const FIXTURES = path.resolve(
  import.meta.dirname,
  '../../rust/crates/pa-domain/src/company/store/fixtures',
);
const NODE_FIXTURE = path.join(FIXTURES, 'node-namespace');
const RUST_FIXTURE = path.join(FIXTURES, 'rust-namespace');
const REGEN = process.env.PA_REGEN_COMPANY_FIXTURES === '1';
const AT = '2026-12-19T10:00:00.000Z';
const PROMPT_TEXT = 'Fixture prompt text: build the board in Rust.';

/** One event per entity kind, every optional field set where the schema has one. */
function fixtureEvents(promptArtifactId: string): CompanyEvent[] {
  const changes: CompanyEvent['changes'][] = [
    [
      {
        entity: 'settings',
        op: 'put',
        id: 'settings',
        value: {
          ...createInitialCompanyState('C:/fixture/workspace').settings,
          verificationProfiles: {
            unit: {
              id: 'unit',
              criterionIds: ['ac-1'],
              commands: [
                { id: 'c1', executable: 'npm', argv: ['test'], cwd: '.', timeoutSeconds: 600 },
              ],
              prerequisites: ['npm ci'],
              outputScopes: ['coverage'],
            },
          },
        },
      },
      {
        entity: 'counters',
        op: 'put',
        id: 'counters',
        value: { session: 2, task: 1, contract: 1 },
      },
    ],
    [
      {
        entity: 'prompt',
        op: 'put',
        id: 'p1',
        value: {
          id: 'p1',
          rawTextArtifactId: promptArtifactId,
          preview: 'Fixture prompt',
          createdAt: AT,
          fragments: [{ id: 'f1', start: 0, end: 14, ordinal: 0 }],
          attachments: [
            {
              artifactId: promptArtifactId,
              fileName: 'notes.txt',
              mediaType: 'text/plain',
              byteLength: 46,
              sha256: 'a'.repeat(64),
            },
          ],
          targetContractId: 'k1',
          targetSessionId: 's1',
          routingReason: 'fixture',
        },
      },
      {
        entity: 'contract',
        op: 'put',
        id: 'k1',
        value: {
          id: 'k1',
          code: 'C-1',
          revision: 2,
          title: 'Fixture contract',
          summary: 'Port the board.',
          promptIds: ['p1'],
          requirements: [
            {
              id: 'r1',
              promptId: 'p1',
              fragmentIds: ['f1'],
              text: 'Build it',
              kind: 'goal',
              status: 'planned',
            },
          ],
          phases: [
            { id: 'ph1', title: 'Phase 1', ordinal: 0, taskIds: ['t1'], acceptanceIds: ['ac-1'] },
          ],
          tasks: [],
          assumptions: ['Rust 1.100'],
          decisions: ['axum'],
          risks: ['scope'],
          acceptance: [
            {
              id: 'ac-1',
              requirementIds: ['r1'],
              description: 'tests pass',
              kind: 'command',
              required: true,
            },
          ],
          relatedFiles: [
            {
              path: 'src/main.rs',
              relation: 'source',
              reason: 'entry',
              artifactId: promptArtifactId,
            },
          ],
          status: 'running',
        },
      },
    ],
    [
      {
        entity: 'task',
        op: 'put',
        id: 't1',
        value: {
          id: 't1',
          code: 'T-1',
          contractId: 'k1',
          phaseId: 'ph1',
          title: 'Write the store',
          requirementIds: ['r1'],
          dependsOn: [],
          workstreamId: 'ws1',
          readScopes: [{ path: 'src', kind: 'directory', operations: ['read', 'list', 'search'] }],
          writeScopes: [{ path: 'src/store.rs', kind: 'file', operations: ['create', 'modify'] }],
          sharedResources: ['Cargo.lock'],
          acceptance: ['ac-1'],
          executionMode: 'session',
          sessionId: 's1',
          status: 'verifying',
          attemptIds: ['a1'],
          routeReason: 'worker',
          relatedFiles: [{ path: 'src/store.rs', relation: 'changed' }],
        },
      },
      {
        entity: 'session',
        op: 'put',
        id: 's1',
        value: {
          id: 's1',
          code: 'S-1',
          name: 'Worker 1',
          role: 'worker',
          workstreamId: 'ws1',
          workspaceKey: 'c:\\fixture\\workspace',
          cwd: 'C:/fixture/workspace',
          requestedModel: 'openai-codex/gpt-6-luna',
          effectiveModel: 'openai-codex/gpt-6-luna',
          nativeSessionId: 'native-1',
          nativeSessionPath: 'C:/fixture/.omp/sessions/native-1.jsonl',
          agentId: 7,
          runEpoch: 3,
          status: 'busy',
          activeTaskId: 't1',
          lastUsedAt: AT,
          contextSnapshot: { tokens: 1234, window: 200000 },
          handoffArtifactId: promptArtifactId,
          insight: {
            observedAt: AT,
            planMode: 'off',
            subagents: [
              {
                id: 'sub-1',
                agent: 'explore',
                status: 'running',
                task: 'read',
                currentTool: 'grep',
                tokens: 1500.5,
                contextTokens: 900,
                contextWindow: 200000,
                costUsd: 0.0125,
                durationMs: 4200,
                completionPercent: 37.5,
              },
            ],
          },
        },
      },
      {
        entity: 'session',
        op: 'put',
        id: 's2',
        value: {
          id: 's2',
          code: 'S-2',
          name: 'Gone',
          role: 'qa',
          workstreamId: 'ws1',
          workspaceKey: 'c:\\fixture\\workspace',
          requestedModel: 'm',
          runEpoch: 0,
          status: 'parked',
          lastUsedAt: AT,
        },
      },
    ],
    [
      {
        entity: 'question',
        op: 'put',
        id: 'q1',
        value: {
          id: 'q1',
          sessionId: 's1',
          taskId: 't1',
          runEpoch: 3,
          nativeToolCallId: 'call-1',
          kind: 'technical_choice',
          title: 'Which runtime?',
          questions: [
            {
              id: 'q1a',
              question: 'Runtime?',
              options: [{ label: 'tokio', description: 'async' }, { label: 'std' }],
              recommended: 0,
              multi: false,
            },
          ],
          actionDigest: 'digest',
          status: 'answered',
          answer: { q1a: ['tokio'] },
          createdAt: AT,
          resolvedAt: AT,
        },
      },
      {
        entity: 'attempt',
        op: 'put',
        id: 'a1',
        value: {
          id: 'a1',
          taskId: 't1',
          sessionId: 's1',
          runEpoch: 3,
          startedAt: AT,
          endedAt: AT,
          status: 'passed',
          changes: [
            {
              path: 'src/store.rs',
              kind: 'create',
              summary: 'new store',
              diffArtifactId: promptArtifactId,
            },
          ],
          evidenceIds: ['e1'],
          qaVerdict: { pass: true, notes: ['ok'] },
          judgeVerdict: { pass: true },
          error: 'none',
        },
      },
      {
        entity: 'evidence',
        op: 'put',
        id: 'e1',
        value: {
          id: 'e1',
          command: { id: 'c1', executable: 'npm', argv: ['test'], cwd: '.', timeoutSeconds: 600 },
          startedAt: AT,
          endedAt: AT,
          exitCode: 0,
          stdoutArtifactId: promptArtifactId,
          prerequisites: ['npm ci'],
          criterionIds: ['ac-1'],
        },
      },
    ],
    [
      {
        entity: 'usage',
        op: 'put',
        id: 's1',
        value: {
          sessionId: 's1',
          nativeSessionId: 'native-1',
          nativeEntryId: 'entry-1',
          role: 'worker',
          model: 'gpt-6-luna',
          provider: 'openai-codex',
          purpose: 'turn',
          input: 1000,
          output: 200,
          cacheRead: 50,
          cacheWrite: 5,
          costUsd: 0.0425,
          timestamp: AT,
          source: 'native_session',
          availability: 'available',
          provenance: 'own_turn',
          toolCallId: 'call-1',
          runEpoch: 3,
          taskId: 't1',
          contractId: 'k1',
        },
      },
      {
        entity: 'quota',
        op: 'put',
        id: 'openai-codex',
        value: {
          provider: 'openai-codex',
          accountId: 'acct',
          accountLabel: 'Fixture',
          note: 'made up',
          windows: [
            {
              id: 'w5h',
              label: '5 h',
              windowLabel: '5-hour',
              durationMs: 18000000,
              shared: true,
              tier: 'pro',
              used: 12.5,
              limit: 100,
              remaining: 87.5,
              usedFraction: 0.125,
              resetAt: AT,
              reportedUnit: 'percent',
              status: 'ok',
            },
          ],
          fetchedAt: AT,
          status: 'available',
        },
      },
      {
        entity: 'report',
        op: 'put',
        id: 'k1',
        value: {
          contractId: 'k1',
          revision: 2,
          requirements: [
            {
              requirementId: 'r1',
              taskIds: ['t1'],
              attemptIds: ['a1'],
              evidenceIds: ['e1'],
              result: 'satisfied',
            },
          ],
          relatedChanges: [{ path: 'src/store.rs', kind: 'modify', summary: 'store' }],
          verificationEvidenceIds: ['e1'],
          advisorNotes: ['fine'],
          usage: [],
          sessions: [
            {
              sessionId: 's1',
              role: 'worker',
              requestedModel: 'm',
              effectiveModel: 'm',
              runEpoch: 3,
              status: 'idle',
            },
          ],
        },
      },
    ],
    [{ entity: 'session', op: 'remove', id: 's2' }],
  ];
  return changes.map((batch, index) => ({
    id: `00000000-0000-4000-8000-${String(index + 1).padStart(12, '0')}`,
    sequence: index + 1,
    at: AT,
    baseRevision: index,
    changes: batch,
  }));
}

function namespaceFiles(dir: string): string[] {
  return fs
    .readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => path.relative(dir, path.join(entry.parentPath, entry.name)));
}

/** Copies a fixture namespace into the namespace a fresh store opens in the temp home. */
async function openWith(fixture: string, keep: (file: string) => boolean) {
  const store = await CompanyStore.open(path.join(tempHome, 'workspace'));
  for (const file of namespaceFiles(fixture).filter(keep)) {
    fs.mkdirSync(path.dirname(path.join(store.namespaceDir, file)), { recursive: true });
    fs.copyFileSync(path.join(fixture, file), path.join(store.namespaceDir, file));
  }
  return store;
}

function replay(journal: string): CompanyState {
  const events = fs
    .readFileSync(journal, 'utf-8')
    .split('\n')
    .filter((line) => line.trim())
    .map((line) => JSON.parse(line) as CompanyEvent);
  return events.reduce(
    applyCompanyEvent,
    createInitialCompanyState(path.join(tempHome, 'workspace')),
  );
}

describe('TC-COMPANY-FILES-01 company namespace files, Node <-> Rust', () => {
  beforeEach(() => {
    tempHome = fs.mkdtempSync(path.join(os.tmpdir(), 'pxl-company-files-'));
    fs.mkdirSync(path.join(tempHome, 'workspace'));
  });
  afterEach(() => fs.rmSync(tempHome, { recursive: true, force: true }));

  it.runIf(REGEN)('regenerates the Node fixture with the Node store', async () => {
    const store = await CompanyStore.open(path.join(tempHome, 'workspace'));
    await store.load();
    const artifactId = await store.writeArtifact(Buffer.from(PROMPT_TEXT, 'utf-8'), 'text/plain');
    for (const event of fixtureEvents(artifactId)) await store.commit(event);
    fs.rmSync(NODE_FIXTURE, { recursive: true, force: true });
    fs.cpSync(store.namespaceDir, NODE_FIXTURE, { recursive: true });
  });

  it('Node reads its own fixture the same from the snapshot and from the journal', async () => {
    const fromSnapshot = await (await openWith(NODE_FIXTURE, () => true)).load();
    expect(fromSnapshot.revision).toBe(6);
    expect(Object.keys(fromSnapshot.sessions)).toEqual(['s1']);
    expect(fromSnapshot).toEqual(replay(path.join(NODE_FIXTURE, 'events.jsonl')));
  });

  it('Node reads the snapshot Rust wrote and it equals the state of the Node fixture', async () => {
    const store = await openWith(RUST_FIXTURE, (file) => file !== 'rust-artifact-id.txt');
    const fromRust = await store.load();
    expect(fromRust).toEqual(replay(path.join(NODE_FIXTURE, 'events.jsonl')));
  });

  it('Node replays the journal Rust wrote without its snapshot', async () => {
    const store = await openWith(
      RUST_FIXTURE,
      (file) => file.startsWith('artifacts') || file === 'events.jsonl',
    );
    expect(await store.load()).toEqual(replay(path.join(NODE_FIXTURE, 'events.jsonl')));
  });

  it('Node pages an artifact Rust wrote and commits on top of the Rust journal', async () => {
    const id = fs.readFileSync(path.join(RUST_FIXTURE, 'rust-artifact-id.txt'), 'utf-8').trim();
    const store = await openWith(RUST_FIXTURE, (file) => file !== 'rust-artifact-id.txt');
    await store.load();
    const page = await store.readArtifact(id, 0, 1024);
    expect(Buffer.from(page.dataBase64, 'base64').toString('utf-8')).toBe(PROMPT_TEXT);
    expect(page).toMatchObject({
      contentType: 'text/plain',
      eof: true,
      totalBytes: PROMPT_TEXT.length,
    });
    await store.commit({
      id: '00000000-0000-4000-8000-000000000099',
      sequence: 7,
      at: AT,
      baseRevision: 6,
      changes: [
        {
          entity: 'counters',
          op: 'put',
          id: 'counters',
          value: { session: 3, task: 1, contract: 1 },
        },
      ],
    });
    expect((await store.load()).revision).toBe(7);
  });
});
