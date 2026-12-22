# Tasks

## 1. Contract

- [x] 1.1 `core/src/orchestra.ts`, `contract/orchestra/*.json`, `claude-stream.jsonl`, `prototype.html`. Owner: integrator.

## 2. Rust (lane A, branch feat/orchestra)

- [x] 2.1 Stream reader and state machine, pure. Tiêu chí: `cargo test -p pa-orchestra` exit 0 with the recorded stream and the fixtures.
  - Files: tạo `rust/crates/pa-orchestra/**`; sửa `rust/Cargo.toml`, `rust/Cargo.lock`. Nhận: 1.1.
  - Done: `cargo test -p pa-orchestra` exit 0 (71 passed, 1 ignored: the real CLI test); new sample `contract/orchestra/subagent-permission.jsonl`.
- [x] 2.2 Process runner with a fake `claude` binary; resume, idle exit, stop, crash, not signed in. Tiêu chí: tests exit 0, no orphan process.
  - Done: `cargo test -p pa-orchestra --test service` exit 0 (13, child process ids checked gone); `--test real_cli -- --ignored` with Claude Code 2.1.355 and the mock exit 0.
- [x] 2.3 Persistence. Tiêu chí: restart, corrupt-file and concurrent-write tests exit 0.
  - Done: `cargo test -p pa-orchestra --test store` exit 0 (4); a second app on the same file is refused (`tests/service.rs`).
- [x] 2.4 Lean server `pa_server::orchestra::serve(config) -> Running { port, token_url, shutdown }` and `pixel-agents orchestra [--port] [--home]`. Tiêu chí: real-socket tests for auth, origin, caps, answer-once, log subscription exit 0.
  - Files: tạo `rust/crates/pa-server/src/orchestra.rs`; sửa `rust/crates/pa-server/src/lib.rs`, `rust/crates/pa-cli/src/{main,args}.rs`.
  - Done: `cargo test -p pa-server --test orchestra` exit 0 (9), `cargo test -p pa-cli` exit 0; `cargo fmt --check` and `cargo clippy --workspace --all-targets -- -D warnings` exit 0.
- [ ] 2.5 Permission flags proven with the real CLI and the mock API.
  - Partly done: `--permission-mode default` + `ask` rules + `permission.rs` proven, also in subagents and over a project's `acceptEdits` default (`--test real_cli -- --ignored` exit 0). Open: a user default of `bypassPermissions` was not run (the probe was blocked by the auto mode check).

## 3. Page (lane B, branch rs/orchestra-ui)

- [x] 3.1 Page, state store, Canvas, Kanban, panel, create form. Tiêu chí: `npm run lint`, tsc, vitest exit 0; production build exit 0.
  - Files: tạo `webview-ui/orchestra.html`, `webview-ui/src/orchestra/**`, `webview-ui/test/orchestra/**`; sửa `webview-ui/vite.config.ts`, `webview-ui/package.json`, lockfile. Nhận: 1.1.
  - Done: `tsc -b` 0, `npm run lint` 0, `npm test` 0 (1880 tests, 49 of this page), `npm run build:webview` 0; page JS 70.9 kB + CSS 4.6 kB gzip; Board output byte-identical.
- [x] 3.2 Reconnect, disconnected and signed-out states, keyboard use, 375/768/1440 without overflow.
  - Done: headless Edge over CDP against a mock socket: 43 interaction checks 0 failed, `responsive-check.ts` 320-2560 exit 0; not run yet against the Rust server.

## 4. App (after 2 and 3)

- [x] 4.1 Tauri serves the page in-process; Node resources removed; close-to-tray and single instance kept. Tiêu chí: `cargo tauri build --bundles nsis` exit 0.
  - Done 2026-12-23: `cargo test -p pa-desktop` 10 passed; `cargo clippy -p pa-desktop --all-targets -- -D warnings` exit 0; `cargo tauri build --bundles nsis` exit 0, installer 4.05 MiB. Closing the window drops the web view; the app stays in the tray.
  - Files: sửa `rust/apps/desktop/**`.
- [x] 4.2 End to end with the real CLI and the mock API; RAM measured.
  - Done 2026-12-23: `node tools/e2e-app.mjs <Orchestra.exe> tools/mock_api.py <out>` exit 0 (real Claude Code, mock API, page driven in headless Edge, then the app on the same home). Private memory with 4 idle conductors: app 6 MB + WebView2 219 MB with the window open, app 5 MB with it closed; one conductor running with two subagents: claude 166 MB.
- [x] 4.3 reviewer + security-reviewer: no open P0-P2.
  - Done 2026-12-23: the core was read by reviewer and security-reviewer, the page by react-reviewer, the shell by reviewer; no P0/P1 open, shell P2 (reserved port) fixed. Open, for the user: a project's own hooks run without a trust question (P2). Open P3: changes of the last second are lost when Windows logs off.
- [ ] 4.4 The user runs one real job on their signed-in account.
