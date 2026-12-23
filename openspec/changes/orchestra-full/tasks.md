# Tasks

## 1. Seams (home machine, first)

- [x] 1.1 Contract types and samples for F1-F12. Files: `core/src/orchestra.ts`, `contract/orchestra/*`.
      Done: `cargo test -p pa-orchestra -p pa-server` exit 0, `npx vitest run` exit 0 (1892 tests), `npx tsc -b` exit 0.
- [x] 1.2 Server seam and page seam, with one feature (F2) through them as the proof. Tiêu chí: `cargo test -p pa-orchestra -p pa-server`, tsc, eslint, vitest exit 0.
      Done (Linux): `cargo fmt --check`, `cargo clippy -p pa-orchestra -p pa-server --all-targets -- -D warnings`, `cargo test -p pa-orchestra -p pa-server`, `npx tsc -b`, `npx eslint .`, `npx vitest run`, `npm run build:webview` all exit 0. Reviewer: no P0/P1, 5 P2 fixed. Not run on Windows.

## 2. Cloud lane A: conductors

- [x] 2.1 F1 worktree per job, changes tab

  Done: Claude jobs run with the Agent tool's isolation "worktree" (proved with the real CLI
  against the mock); merging a job branch into a working branch does not ask, into main/master it does.
  "Thay đổi" tab: files and diff, secret files never shown. omp jobs share the project folder.

- [x] 2.2 F3 omp engine, F4 account per conductor

  Done: conductor on `omp --mode rpc-ui` behind a permission gate extension that fails
  closed; accounts are the folders listed in `orchestra-accounts.json`, only names reach the page.

- [x] 2.3 F8 cloud machines

  Done: state read without waking a machine; plan, then one confirmation showing machine,
  push address and branch before anything leaves. Tested with a fake fleet only. Details: handoff-a.md.

## 3. Cloud lane B: around the work

- [x] 3.1 F7 search and history, F9 library in the message box
  - Done: Ctrl K over jobs, conversations and ledger (read-only, redacted); "/" lists user and project skills and prompts (plugin skills not listed).
- [x] 3.2 F6 sessions started elsewhere
  - Done: "Phiên khác" lists and reads Claude Code, omp and herdr sessions; takes over a stopped Claude one; a live or doubtful one is refused.
- [x] 3.3 F10 voice, F11 read-only link
  - Done: mic with a one-time Groq notice and a no-key message; read-only link on its own loopback listener and token, secrets hidden, ends by hand, time, conductor and app.

## 4. Home lane C: Windows

- [x] 4.1 F5 terminal
      Done: `cargo test -p pa-orchestra -p pa-server -p pa-desktop` exit 0 (379), `npx vitest run` exit 0 (1912), a real PowerShell typed into from headless Edge at 1440, 768 and 375.
- [x] 4.2 F12 folder picker, notification, start with Windows, pasted images
      Done: same checks; fmt, clippy, tsc, eslint, build:webview exit 0; reviewers: no P0/P1, P2 fixed (the folder dialog holding other requests only told on the page). Not seen for real: the dialog, a notification, a start with Windows, the built app.

## 5. Together

- [x] 5.1 Merge the lanes; full tests on Windows; screenshots 375/768/1440
      Done on 4b0ba002 from an empty target folder: fmt, clippy, `cargo test -p pa-orchestra -p pa-server -p pa-desktop` exit 0 (478), tsc, eslint, `npx vitest run` exit 0 (1955), build:webview exit 0.
- [x] 5.2 End to end with the real CLI and the mock API; memory measured
      Done: `orchestra-app/tools/e2e-app.mjs` exit 0 (jobs, permission, terminal, share, "/", search, app window closed and reopened). Four idle conductors: app 6 MB + WebView2 148 MB, 5 MB with the window closed. Not seen for real: the folder dialog, a notification, the microphone, a start with Windows, a cloud machine, a second account.
- [x] 5.3 reviewer, react-reviewer, security-reviewer: no open P0-P2
      Done per lane and once on the merge; the last fixes (5a2a9d8e..4b0ba002) are covered by tests, not by another review.
- [x] 5.4 New installer
      Done: `cargo tauri build --bundles nsis` exit 0, 8.47 MiB.
