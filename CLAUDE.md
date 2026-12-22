# Pixel Agents — Compressed Reference

Full-screen board for Company runs on OMP: a Director plans a Contract, the user approves it, Workers execute, QA and a Judge verify, all on a seven-lane board. Ships as a **VS Code extension** and an **`npx pixel-agents` standalone CLI** from the same source tree; the browser CLI is the supported surface. The server still carries the legacy Claude Code tracking runtime and office assets; the webview no longer renders the pixel office.

`CONTEXT.md` is the canonical glossary — read it for what terms like Agent, Sub-agent, Teammate, Lead, Adopt, or Headless agent mean here, and use its vocabulary in code, comments, and docs.

## Architecture (summary)

```
core/        protocol + interfaces (zero runtime side effects), AsyncAPI contract
server/      lifecycle runtime + Fastify HTTP/WS server, providers, company board backend, ledger, fleet
webview-ui/  React 19 board UI (depends only on core/)
adapters/vscode/  VS Code surface (composes core + server)
e2e/         Playwright suite (company board against a scripted OMP)
```

Two artifacts from one tree: the VS Code extension (`.vsix`) and the `npx pixel-agents` CLI (browser board, same protocol over WebSocket). Full tree, file roles and distribution: `docs/reference/architecture-tree.md`.

## Reference router (read the doc BEFORE editing that area)

Long subsystem detail lives in `docs/reference/` (verbatim from the old CLAUDE.md) and in OpenViking at `viking://resources/omp-global/pixel-agents-reference/` (`ov find "<topic>" --uri viking://resources/omp-global/pixel-agents-reference`). Grep the repo doc first; use `ov find` only for a fuzzy topic.

| If the task touches…                                                                                                        | Read                                   |
| --------------------------------------------------------------------------------------------------------------------------- | -------------------------------------- |
| file/layer ownership, `core/ server/ adapters/ webview-ui/` tree, distribution                                              | `docs/reference/architecture-tree.md`  |
| `core/asyncapi.yaml`, a ClientMessage/ServerMessage, `MessageTransport`, `/ws`                                              | `docs/reference/protocol-transport.md` |
| `HookProvider`, `TeamProvider`, teammates, sub-agents, background `Agent(...)` spawns                                       | `docs/reference/provider-teams.md`     |
| `AgentRuntime`, store, scanners, timers, `/ws` auth tiers, `~/.pixel-agents/*`, context gauge, JSONL tracking               | `docs/reference/server-runtime.md`     |
| board UI, lanes, composer, squad leader/judge/scheduler, work items, herdr, folders, Cây git, remote access, browser reaper | `docs/reference/board-ui.md`           |
| Cloud page, fleet hub/agents, snapshots, verdicts, remote commands, "Dọn & lên staging"                                     | `docs/reference/fleet.md`              |
| sprites, furniture, floors, walls, tileset import scripts                                                                   | `docs/reference/asset-system.md`       |
| adding/running tests, Playwright E2E, reproducing a CI failure                                                              | `docs/reference/testing-ci.md`         |
| hook consent/installer, past bugs, "why is it like this", manual hook testing                                               | `docs/reference/decisions-lessons.md`  |

## Invariants (never break; detail in the docs above)

- **Layering**: `core/` imports nothing; `server/` only `core/`; `webview-ui/` only `core/`; `adapters/vscode/` `core/` + `server/`. The standalone CLI never imports `adapters/vscode/` and vice versa.
- **Protocol**: `core/asyncapi.yaml` is the contract. `core/src/messages.ts` is generated (`npm run asyncapi:generate`), never hand-edited; CI fails on any drift. Every message sets `additionalProperties: false`.
- **One transport branch**: only `createTransport()` in `webview-ui/src/transport/index.ts` knows VS Code vs WebSocket. No module under `server/` calls a transport directly; everything goes through `AgentStateStore` events and the broadcast layer.
- **Server owns status**: the board only asks (`company*` commands) and never decides task/work-item status. Every new ClientMessage is privileged by default (read-only clients get `webviewReady` and nothing else); a privileged socket is proved by the token, never by peer address, `Host` or `Origin`.
- **Safety**: no shell for spawned tools (argv arrays); never print or log the server token; ledger/squad/herdr code never edits `activity.db`, removes worktrees or branches on its own, or answers a blocked agent.
- **Consent/hooks**: consent before the FIRST write to a settings file; hooks-off is persisted only after a successful uninstall; never rewrite a settings shape we did not author; hook identity is anchored at both ends of the command's first token.
- **Vocabulary**: use `CONTEXT.md` terms. Board user-facing strings are Vietnamese; code, comments and commits follow the repo language rules.
- **Constants and style**: no magic numbers or colours inline (see Constants Policy); `company-ui` styling rules and the custom ESLint rules are `error`-level.
- **Tests**: add a test for each behaviour change; E2E pins user-facing behaviour, webview unit tests cover reducers/views. Keep `e2e/README.md` in sync via `npm run e2e:inventory`.

## Build & Dev

**npm workspaces monorepo** (`server`, `webview-ui`). A single `npm install` at the root installs deps for all workspaces; `cd webview-ui && npm install` is redundant.

```bash
npm install                # installs root + workspaces in one shot
npm run compile            # asyncapi:generate, check-types, lint, esbuild, vite
npm run build              # alias for compile
npm run package            # production build (esbuild --production)
npm test                   # webview + server vitest
npm run e2e                # Playwright
```

`esbuild.js` runs three bundles:

1. **Extension** (`dist/extension.js`) from `adapters/vscode/extension.ts`. External: `vscode`.
2. **CLI** (`dist/cli.js`) from `server/src/cli.ts`. Externals pulled at install time (`fastify`, `@fastify/*`).
3. **Hook scripts** (`dist/hooks/claude-hook.js`) from `server/src/providers/hook/claude/hooks/claude-hook.ts`. CJS, shebang.

`define: { 'process.env.PIXEL_AGENTS_VERSION': JSON.stringify(version) }` stamps the package version into all bundles.

**Watch mode**:

```bash
npm run watch                       # parallel esbuild watch + tsc --noEmit watch
cd webview-ui && npm run dev        # Vite dev server (separate terminal)
```

The webview Vite dev server is **not** included in `npm run watch` — it has to be run separately.

**F5 in VS Code** launches the Extension Development Host with the local extension loaded.

### CI

Single workflow runs (in order): install, lint, `asyncapi:validate`, `asyncapi:generate` + drift check, `e2e:inventory` + drift check, `check-types`, `test:server`, `test:webview`, `e2e` (3-OS x 3-shard matrix: Linux, macOS, Windows), `package`, then a PR-only Vercel preview deploy of the combined Allure report (gated on secrets; gracefully skips on forks, non-blocking on failure). Pushes to `main` run the checks but never deploy to Vercel.

The drift checks are the central guarantees: `core/asyncapi.yaml` ↔ `core/src/messages.ts` stay in lockstep; `e2e/README.md` stays in sync with the spec list.

## TypeScript Constraints

- **No `enum`** (`erasableSyntaxOnly` in webview) — use `as const` objects.
- **`import type`** required for type-only imports (`verbatimModuleSyntax` in webview; convention in extension).
- **`noUnusedLocals` / `noUnusedParameters`** — strict everywhere.
- **`.js` extensions** on all relative imports in extension + server (Node16 module resolution).
- **Module Node16, target ES2022** in the extension/server. **`erasableSyntaxOnly`, `verbatimModuleSyntax`, `noFallthroughCasesInSwitch`** in the webview.

## Constants Policy

All magic numbers and strings are centralized — never inline:

| Where                                 | What lives there                                                                                                                        |
| ------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| `server/src/constants.ts`             | All timing/scanning constants (`PERMISSION_TIMER_DELAY_MS`, `TEXT_IDLE_DELAY_MS`, scanner intervals) shared by extension and standalone |
| `adapters/vscode/constants.ts`        | VS Code-only IDs, command names, workspace state keys                                                                                   |
| `core/src/constants.ts`               | Protocol-level constants (e.g., transport state names)                                                                                  |
| `webview-ui/src/constants.ts`         | xterm theme and terminal sizes (concrete colour strings xterm needs)                                                                    |
| `webview-ui/src/company/constants.ts` | Board lane order/labels, batching and paging sizes mirrored from the server                                                             |
| `webview-ui/src/index.css` `:root`    | CSS custom properties (`--pixel-bg`, `--pixel-border`, `--pixel-accent`, ...) for React inline styles and CSS                           |

## Error Handling

- **Try-catch with graceful degradation** — errors logged but never crash the extension.
- **Malformed JSONL lines** silently ignored (catch block in `processTranscriptLine`).
- **Missing assets** logged with warning, operation continues with null/fallback.
- No centralized error reporting or telemetry.

## Logging

Use `console.log`/`error`/`warn` with prefixed context:

- Extension: `[Pixel Agents]`, `[Extension]`
- Asset loading: `[AssetLoader]`
- Webview: `[Webview]`

## Project Identity

- Extension ID: `pablodelucca.pixel-agents` (VS Code Marketplace + Open VSX)
- npm package: `pixel-agents` (CLI bin: `pixel-agents`)
- GitHub: `https://github.com/pixel-agents-hq/pixel-agents`
- License: MIT
