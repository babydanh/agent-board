# Proposal

## Why

The user wants the board backend in Rust (axum + tokio) and, later, a desktop app built with Tauri 2 instead of `npx pixel-agents` + `scripts/board-start.ps1`. Today the backend is `server/`: 73,679 lines of TypeScript in 229 source files on Fastify, plus a separate Node PTY helper (`dist/company-pty-host.js`), `@xterm/headless` mirrors and `node:sqlite`. Shipping it as an app means shipping Node, native `node-pty` and the bundled JS; a single Rust binary (and a Tauri shell around it) removes that.

Measured 2026-12-18 (not a reason on its own, recorded so nobody expects a RAM miracle): the board server is not among the heavy processes on this machine; 14 Claude sessions take ~2.9 GB and the ~23 PowerShell shells that herdr panes open take ~2.6 GB. The gain of this change is packaging, startup and one runtime, not session RAM.

## What Changes

- A Cargo workspace `rust/` with layered crates: `pa-protocol` (types generated from `core/asyncapi.yaml`), `pa-rpc` (host↔Node RPC), `pa-domain` (pure logic), `pa-os` (process, PTY, pipe, git, sqlite adapters), `pa-services` (ported services), `pa-server` (axum front door, final phase), `pa-cli` (the `pixel-agents` binary, same flags as `server/src/cli.ts`), and `apps/desktop` (Tauri 2).
- Inverted strangler migration (chosen after an Opus review rejected the "Rust front door" variant): a Rust host process starts first and launches the existing Node server as its child. Node keeps the browser protocol, auth and egress. Service by service, the objects that Node's wiring injects into the company runtime (PTY host, herdr link, ledger service, project store, library readers, fleet client, usage/quota, voice, browser reaper) are re-implemented in Rust and reached through a local RPC stub with the identical TypeScript interface, so each service has exactly one owner at any time.
- An early Tauri 2 app (Rust host + bundled Node child) so packaging is proven long before Node disappears.
- Final flip: the front door (axum `/ws`, auth tiers, egress gate) moves to Rust together with the company runtime, behind `--engine rust|node`; then Node is removed and the app hosts everything in-process.
- A language-neutral contract suite (`contract/`) with per-domain fakes, comparing replies per request id, as the parity gate for every step.
- Legacy code that the webview no longer renders (pixel office, legacy Claude hook tracking, ~9.4k lines) is not ported, pending the user's decision D2.

## Out of scope

- Rewriting the React webview (`webview-ui/`); it stays and keeps talking the same protocol.
- `company/ompBridgeExtension.ts` (2,570 lines): it runs inside the omp process, so it stays TypeScript and is shipped as a resource file.
- `relay/` and `fleet/*.mjs` (hub, reporters): separate processes with no code coupling to `server/`; they keep working against the Rust server unchanged. Porting them is a separate change.
- Lowering the RAM of Claude sessions or herdr shells (separate topic, see Why).
- Pushing `main`, releasing to npm, or code-signing the app.

## Decisions the user must make before apply

- D1 VS Code extension: retire it at cutover (recommended; the browser board is the supported surface) or keep it frozen on the last TypeScript release.
- D2 Legacy office and Claude hook tracking: drop (recommended) or port.
- D3 Rust skills: which of the candidate skills to install (design §11); nothing is installed without the user's yes.
- D5 Early Tauri app with bundled Node (task 1.5): do it (recommended, proves packaging early) or wait for P4.
- D4 Worktrees and subagents in this repo: this repo is outside the three project repos, so creating the integration and chain worktrees needs the user's explicit permission ("apply" on this change counts as that permission only if the user says so).

## Capabilities

### New Capabilities

- `rust-board-server`: the Rust server's external behaviour: protocol and on-disk parity with the Node server, strangler fallback, auth, terminal snapshots, process safety, and the desktop app.

### Modified Capabilities

- (none: the behaviour the webview sees is unchanged by design)

## Impact

- New: `rust/**`, `contract/**`, `scripts/generate-rust-messages.ts`, CI jobs for `cargo fmt`, `clippy`, `cargo test` and the contract suite on Windows, macOS and Linux.
- Changed (TypeScript, small per step): the service-assembly files `server/src/cli.ts`, `server/src/httpServer.ts`, `server/src/company/workspaceCompanyHost.ts` (construct an RPC stub instead of the Node class for each service listed in `PIXEL_AGENTS_RUST_SERVICES`); new `server/src/rust/` (RPC client + stubs); `scripts/board-start.ps1` (launch the Rust host).
- Removed at P4 (after D1/D2 and two weeks on `--engine rust`): the Node child, `server/src/rust/` stubs and later `server/` itself.
- Review history: v1 (Rust front door + type routing) was blocked by an Opus architecture review on 2026-12-18 (3 P0: in-process coupling of the "independent" domains, multi-domain replies to one request, unspecified upstream privilege tier); v2 is this inverted strangler.
