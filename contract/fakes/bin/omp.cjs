'use strict';
/**
 * Fake omp CLI (OMP_CLI_ENTRY, run by the BUN runtime the launcher points at
 * node). Answers the read-only subcommands the board runs: `usage` (limits,
 * --history, clients) and `ps` (--all, info, stop). A config key with the
 * same name replaces the default payload: usage, history, clients, ps, psInfo.
 */
const { start } = require('./_common.cjs');

const { args, config } = start('omp');

const T0 = 1_790_914_741_315;

const USAGE = {
  generatedAt: T0,
  reports: [
    {
      provider: 'openai-codex',
      fetchedAt: T0 - 56_814,
      limits: [
        {
          id: 'openai-codex:primary',
          label: '7 days',
          window: {
            id: '7d',
            label: '7 days',
            durationMs: 604_800_000,
            resetsAt: T0 + 440_235_685,
          },
          amount: { used: 27, limit: 100, remaining: 73, usedFraction: 0.27, unit: 'percent' },
          status: 'ok',
        },
      ],
      metadata: { planType: 'plus', email: 'fa*', accountId: 'ke*' },
    },
  ],
  accountsWithoutUsage: [],
  disabledCredentials: [],
  capacity: {},
};

const HISTORY = {
  generatedAt: T0,
  sinceMs: T0 - 7 * 86_400_000,
  entries: [
    {
      recordedAt: T0 - 3_600_000,
      provider: 'openai-codex',
      accountKey: 'openai-codex:ke*',
      accountId: 'ke*',
      limitId: 'openai-codex:primary',
      label: '7 days',
      windowLabel: '7d',
      usedFraction: 0.27,
      status: 'ok',
      resetsAt: T0 + 440_235_685,
    },
  ],
};

const CLIENTS = {
  generatedAt: T0,
  sinceMs: T0 - 7 * 86_400_000,
  clients: [
    {
      installId: 'fake-install-1',
      hostname: 'fake-host',
      firstSeen: T0 - 7 * 86_400_000,
      lastSeen: T0,
      providers: [
        {
          provider: 'openai-codex',
          requests: 2,
          inputTokens: 40,
          outputTokens: 20,
          cacheReadTokens: 0,
          cacheWriteTokens: 0,
          costUsd: 0.25,
        },
      ],
    },
  ],
};

function reply(value) {
  process.stdout.write(typeof value === 'string' ? value : JSON.stringify(value));
  process.exit(0);
}

const [command, ...rest] = args;
if (command === 'usage' && rest.includes('--history')) reply(config.history ?? HISTORY);
if (command === 'usage' && rest[0] === 'clients') reply(config.clients ?? CLIENTS);
if (command === 'usage') reply(config.usage ?? USAGE);
if (command === 'ps' && rest[0] === '--all') reply(config.ps ?? []);
if (command === 'ps' && rest[0] === 'info') reply(config.psInfo ?? {});
if (command === 'ps' && rest[0] === 'stop') reply('');
process.stderr.write('fake omp: unsupported command ' + args.join(' ') + '\n');
process.exit(2);
