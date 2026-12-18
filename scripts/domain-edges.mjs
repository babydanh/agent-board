#!/usr/bin/env node
/**
 * Domain edges of the services task 0.3 maps for the Rust port (openspec change
 * server-rust-axum-tauri, design §5.7): who imports each service module and where
 * each service object is constructed. Prints CSV
 *   service,interface,consumer,file:line
 * An import row names the imported symbol and the importing file; a construction
 * row names the factory and `<file>#<variable>`.
 *
 * --check   exit 1 when an edge (service,interface,consumer; line numbers ignored)
 *           is missing from the allow-list, so a new consumer of a service that is
 *           being moved to Rust is a conscious decision.
 * --root    repo root to scan (default: this script's parent folder).
 * --allow   allow-list file (default: <root>/scripts/domain-edges.allow.json).
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

/** The P2 candidates: modules that define each service object, and the calls that construct it. */
const SERVICES = [
  {
    service: 'pty-host',
    modules: ['server/src/company/ptyClient', 'server/src/company/ptyHost'],
    factories: ['PtyClient.start', 'new PtyClient', 'new PtyHost'],
  },
  {
    service: 'herdr',
    modules: ['server/src/herdr/herdrLink', 'server/src/herdr/sleepingSessions'],
    factories: ['createHerdrLink', 'new SleepRegistry'],
  },
  {
    service: 'ledger',
    modules: [
      'server/src/ledger/ledgerService',
      'server/src/ledger/ledgerRuntime',
      'server/src/ledger/ledgerDb',
    ],
    factories: ['createLedgerService', 'new LedgerService', 'openLedgerSource'],
  },
  {
    service: 'usage',
    modules: ['server/src/company/usagePage', 'server/src/company/quotaService'],
    factories: ['createUsageReader', 'new OmpQuotaService'],
  },
  {
    service: 'voice',
    modules: ['server/src/voice/voiceRoutes'],
    factories: ['registerVoiceRoutes'],
  },
  {
    service: 'browser-reaper',
    modules: ['server/src/company/browserReaper', 'server/src/company/browserReaperProbes'],
    factories: ['createBrowserReaper', 'createBrowserReaperHostDeps'],
  },
  {
    service: 'folder-picker',
    modules: ['server/src/company/folderPicker'],
    factories: ['pickFolder'],
  },
];

const SCAN_DIRS = ['server/src', 'adapters'];
const SKIP_DIRS = new Set(['node_modules', 'dist', 'out', '__tests__']);
const SOURCE_FILE = /\.(ts|tsx|mts)$/;
const NOT_SOURCE = /\.(test|spec)\.|\.d\.ts$/;
const STATIC_IMPORT =
  /^[ \t]*(?:import|export)\s+(?:type\s+)?((?:[\w$]+\s*,\s*)?(?:\{[^}]*\}|\*(?:\s+as\s+[\w$]+)?|[\w$]+))\s+from\s+['"]([^'"]+)['"]/gm;
const DYNAMIC_IMPORT = /\bimport\(\s*['"]([^'"]+)['"]\s*\)/g;

function parseArgs(argv) {
  const args = {
    check: false,
    root: path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..'),
    allow: null,
  };
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--check') args.check = true;
    else if (argv[i] === '--root') args.root = path.resolve(argv[++i]);
    else if (argv[i] === '--allow') args.allow = path.resolve(argv[++i]);
    else throw new Error(`unknown argument: ${argv[i]}`);
  }
  args.allow ??= path.join(args.root, 'scripts', 'domain-edges.allow.json');
  return args;
}

function listSources(root) {
  const found = [];
  const walk = (dir) => {
    if (!fs.existsSync(dir)) return;
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        if (!SKIP_DIRS.has(entry.name)) walk(full);
      } else if (SOURCE_FILE.test(entry.name) && !NOT_SOURCE.test(entry.name)) {
        found.push(full);
      }
    }
  };
  for (const dir of SCAN_DIRS) walk(path.join(root, dir));
  return found;
}

const toRel = (root, file) => path.relative(root, file).split(path.sep).join('/');
const stripExt = (rel) => rel.replace(/\.(m?[jt]sx?)$/, '');
const lineAt = (text, index) => text.slice(0, index).split('\n').length;

/** Imported symbol names of one import clause; `* as x` is `*`, a default import is `default`. */
function importedNames(clause) {
  const names = [];
  const braces = clause.match(/\{([^}]*)\}/);
  const outside = clause
    .replace(/\{[^}]*\}/, '')
    .split(',')
    .map((part) => part.trim())
    .filter(Boolean);
  for (const part of outside) names.push(part.startsWith('*') ? '*' : 'default');
  for (const item of braces ? braces[1].split(',') : []) {
    const name = item
      .trim()
      .replace(/^type\s+/, '')
      .split(/\s+as\s+/)[0]
      .trim();
    if (name) names.push(name);
  }
  return names;
}

function factoryPattern(factory) {
  const escaped = factory.replace(/^new\s+/, '').replace(/[.$]/g, (c) => `\\${c}`);
  return factory.startsWith('new ')
    ? new RegExp(`\\bnew\\s+${escaped}\\s*\\(`, 'g')
    : new RegExp(`(?<![\\w$.])${escaped}\\s*\\(`, 'g');
}

/** The variable a construction is assigned to on its line, or `call`. */
function assignedName(text, index) {
  const lineStart = text.lastIndexOf('\n', index) + 1;
  const before = text.slice(lineStart, index);
  const match = before.match(
    /(?:(?:const|let|var)\s+([\w$]+)|(this\.[\w$#]+|[\w$]+))\s*=\s*(?:await\s+)?$/,
  );
  return match ? (match[1] ?? match[2]) : 'call';
}

function importEdges(root, file, text, moduleOwner) {
  const rel = toRel(root, file);
  const ownService = moduleOwner.get(stripExt(rel));
  const edges = [];
  const add = (specifier, names, index) => {
    if (!specifier.startsWith('.')) return;
    const target = stripExt(toRel(root, path.resolve(path.dirname(file), specifier)));
    const service = moduleOwner.get(target);
    if (service === undefined || service === ownService) return;
    for (const name of names)
      edges.push({ service, iface: name, consumer: rel, at: `${rel}:${lineAt(text, index)}` });
  };
  for (const m of text.matchAll(STATIC_IMPORT))
    add(m[2], importedNames(m[1]), m.index + m[0].search(/\S/));
  for (const m of text.matchAll(DYNAMIC_IMPORT)) add(m[1], ['import()'], m.index);
  return edges;
}

function constructionEdges(root, file, text, moduleOwner) {
  const rel = toRel(root, file);
  const ownService = moduleOwner.get(stripExt(rel));
  const edges = [];
  for (const { service, factories } of SERVICES) {
    if (service === ownService) continue;
    for (const factory of factories) {
      for (const m of text.matchAll(factoryPattern(factory))) {
        const consumer = `${rel}#${assignedName(text, m.index)}`;
        edges.push({ service, iface: factory, consumer, at: `${rel}:${lineAt(text, m.index)}` });
      }
    }
  }
  return edges;
}

export function collectEdges(root) {
  const moduleOwner = new Map(
    SERVICES.flatMap(({ service, modules }) => modules.map((m) => [m, service])),
  );
  const edges = listSources(root).flatMap((file) => {
    const text = fs.readFileSync(file, 'utf8').replace(/\r\n/g, '\n');
    return [
      ...importEdges(root, file, text, moduleOwner),
      ...constructionEdges(root, file, text, moduleOwner),
    ];
  });
  const byLocation = (a, b) => a.at.localeCompare(b.at, 'en', { numeric: true });
  return edges.sort(
    (a, b) =>
      a.service.localeCompare(b.service) || byLocation(a, b) || a.iface.localeCompare(b.iface),
  );
}

const edgeKey = (edge) => `${edge.service},${edge.iface},${edge.consumer}`;

function check(edges, allowFile) {
  const allowed = new Set(JSON.parse(fs.readFileSync(allowFile, 'utf8')).edges);
  const missing = edges.filter((edge) => !allowed.has(edgeKey(edge)));
  const seen = new Set(edges.map(edgeKey));
  for (const stale of [...allowed].filter((key) => !seen.has(key))) {
    console.error(`domain-edges: allow-list entry no longer found (remove it): ${stale}`);
  }
  for (const edge of missing)
    console.error(`domain-edges: edge not in allow-list: ${edgeKey(edge)} (${edge.at})`);
  if (missing.length > 0) return 1;
  console.log(`domain-edges: ${edges.length} edges, all in the allow-list`);
  return 0;
}

function main() {
  const args = parseArgs(process.argv.slice(2));
  const edges = collectEdges(args.root);
  if (args.check) {
    process.exitCode = check(edges, args.allow);
    return;
  }
  console.log('service,interface,consumer,file:line');
  for (const edge of edges) console.log(`${edgeKey(edge)},${edge.at}`);
}

main();
