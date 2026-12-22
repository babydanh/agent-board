# Tasks

## 1. Contract

- [x] 1.1 `core/src/orchestra.ts`, `contract/orchestra/*.json`, `claude-stream.jsonl`, `prototype.html`. Owner: integrator.

## 2. Rust (lane A, branch feat/orchestra)

- [ ] 2.1 Stream reader and state machine, pure. Tiêu chí: `cargo test -p pa-orchestra` exit 0 with the recorded stream and the fixtures.
  - Files: tạo `rust/crates/pa-orchestra/**`; sửa `rust/Cargo.toml`, `rust/Cargo.lock`. Nhận: 1.1.
- [ ] 2.2 Process runner with a fake `claude` binary; resume, idle exit, stop, crash, not signed in. Tiêu chí: tests exit 0, no orphan process.
- [ ] 2.3 Persistence. Tiêu chí: restart, corrupt-file and concurrent-write tests exit 0.
- [ ] 2.4 Lean server `pa_server::orchestra::serve(config) -> Running { port, token_url, shutdown }` and `pixel-agents orchestra [--port] [--home]`. Tiêu chí: real-socket tests for auth, origin, caps, answer-once, log subscription exit 0.
  - Files: tạo `rust/crates/pa-server/src/orchestra.rs`; sửa `rust/crates/pa-server/src/lib.rs`, `rust/crates/pa-cli/src/{main,args}.rs`.
- [ ] 2.5 Permission flags proven with the real CLI and the mock API.

## 3. Page (lane B, branch rs/orchestra-ui)

- [x] 3.1 Page, state store, Canvas, Kanban, panel, create form. Tiêu chí: `npm run lint`, tsc, vitest exit 0; production build exit 0.
  - Files: tạo `webview-ui/orchestra.html`, `webview-ui/src/orchestra/**`, `webview-ui/test/orchestra/**`; sửa `webview-ui/vite.config.ts`, `webview-ui/package.json`, lockfile. Nhận: 1.1.
  - Done: `tsc -b` 0, `npm run lint` 0, `npm test` 0 (1880 tests, 49 of this page), `npm run build:webview` 0; page JS 70.9 kB + CSS 4.6 kB gzip; Board output byte-identical.
- [x] 3.2 Reconnect, disconnected and signed-out states, keyboard use, 375/768/1440 without overflow.
  - Done: headless Edge over CDP against a mock socket: 43 interaction checks 0 failed, `responsive-check.ts` 320-2560 exit 0; not run yet against the Rust server.

## 4. App (after 2 and 3)

- [ ] 4.1 Tauri serves the page in-process; Node resources removed; close-to-tray and single instance kept. Tiêu chí: `cargo tauri build --bundles nsis` exit 0.
  - Files: sửa `rust/apps/desktop/**`.
- [ ] 4.2 End to end with the real CLI and the mock API; RAM measured.
- [ ] 4.3 reviewer + security-reviewer: no open P0-P2.
- [ ] 4.4 The user runs one real job on their signed-in account.
