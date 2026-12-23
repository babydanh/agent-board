# Tasks

## 1. Seams (home machine, first)

- [x] 1.1 Contract types and samples for F1-F12. Files: `core/src/orchestra.ts`, `contract/orchestra/*`.
      Done: `cargo test -p pa-orchestra -p pa-server` exit 0, `npx vitest run` exit 0 (1892 tests), `npx tsc -b` exit 0.
- [ ] 1.2 Server seam and page seam, with one feature (F2) through them as the proof. Tiêu chí: `cargo test -p pa-orchestra -p pa-server`, tsc, eslint, vitest exit 0.
      Done (Linux): `cargo fmt --check`, `cargo clippy -p pa-orchestra -p pa-server --all-targets -- -D warnings`, `cargo test -p pa-orchestra -p pa-server`, `npx tsc -b`, `npx eslint .`, `npx vitest run`, `npm run build:webview` all exit 0. Reviewer: no P0/P1, 5 P2 fixed. Not run on Windows.

## 2. Cloud lane A: conductors

- [ ] 2.1 F1 worktree per job, changes tab
- [ ] 2.2 F3 omp engine, F4 account per conductor
- [ ] 2.3 F8 cloud machines

## 3. Cloud lane B: around the work

- [x] 3.1 F7 search and history, F9 library in the message box
  - Done: Ctrl K over jobs, conversations and ledger (read-only, redacted); "/" lists user and project skills and prompts (plugin skills not listed).
- [x] 3.2 F6 sessions started elsewhere
  - Done: "Phiên khác" lists and reads Claude Code, omp and herdr sessions; takes over a stopped Claude one; a live or doubtful one is refused.
- [x] 3.3 F10 voice, F11 read-only link
  - Done: mic with a one-time Groq notice and a no-key message; read-only link on its own loopback listener and token, secrets hidden, ends by hand, time, conductor and app.

## 4. Home lane C: Windows

- [ ] 4.1 F5 terminal
- [ ] 4.2 F12 folder picker, notification, start with Windows, pasted images

## 5. Together

- [ ] 5.1 Merge the lanes; full tests on Windows; screenshots 375/768/1440
- [ ] 5.2 End to end with the real CLI and the mock API; memory measured
- [ ] 5.3 reviewer, react-reviewer, security-reviewer: no open P0-P2
- [ ] 5.4 New installer
