Shared files have one owner at a time: `core/src/orchestra.ts` with its generated contracts, `wire.rs`, `conductor.rs`, `tasks.md` belong to the main session. Test first, see it red for the right reason, then code. After each group: `cargo test -p pa-orchestra -p pa-server`, `cargo clippy -p pa-orchestra -p pa-server --all-targets -- -D warnings`, webview `tsc -b`, eslint, vitest, each with its real exit code written below the task.

## 0. Map

- [ ] 0.1 Read what design.md names, then write below every task its exact `Files:`, `Giao:` / `Nhận:` (signatures) and the test names. Check: `npx openspec validate orchestra-open-desk --strict` → exit 0

## 1. Never locked (first: this hurts today)

- [x] 1.1 Places count workers only; one that waits for an answer holds none; conductors always start. Check: `cargo test -p pa-orchestra` with a test of full places, asking workers and a message to the conductor → exit 0
  - Files: `pa-orchestra/src/conductor/seats.rs`, `conductor.rs`, `conductor/screen.rs`, `service/tree.rs`, tests `reach.rs`, `consent.rs`, `adding.rs`, `service.rs`
  - Giao: `places_held(&[Conductor]) -> usize`; `Orchestra.queued` only on a worker
  - Kết quả: `cargo test -p pa-orchestra` → exit 0 (358 xanh). Tests cũ theo luật cũ đã đổi: `four` là thợ, `two_workers_in_one_folder_take_turns` chạy trong thư mục không phải repo
- [x] 1.2 A message in the middle of a turn, or with a question open, is accepted and shown as received; the box is enabled in every state, the label "Đợi chỗ" never shows on a conductor. Check: Rust and vitest tests → exit 0
  - Files: `webview-ui/src/company/canvas/{Tile,Settings}.tsx`, `canvasModel.ts`, `roles.ts`, `orchestra/{client.ts,MessageForm.tsx}`; tests TC-REACH-01…04
  - Kết quả: vitest 2325 xanh → exit 0; `tsc -b` → 0; eslint → 0; clippy → 0. `cargo test -p pa-server` → 101: 5 test đỏ (`orchestra_routine` 1, `orchestra_sessions` 4) đỏ y hệt trên bản gốc 1d8f7474 trên máy Linux này

## 2. Full rights

- [ ] 2.1 `full_rights` apart from `ask_plan`, default on, old files too; switch "Toàn quyền" in the settings with one line saying what still asks. Check: `cargo test -p pa-orchestra -p pa-server` → exit 0
- [ ] 2.2 Hidden programs and screens get the same rule; walk `permission.rs` with 60 everyday commands of real work (gh, docker logs, node -e, python heredoc, psql read, pnpm, cargo) and none asks, 30 that reach others and all ask. Check: test tables → exit 0

## 3. Trace

- [ ] 3.1 Trace files as in D4: writer, masking, cap, rolling, reading by page. Check: `cargo test -p pa-orchestra trace` → exit 0
- [ ] 3.2 A tile shows "$ command", its output and exit; "+N dòng" opens in place. Check: vitest → exit 0
- [ ] 3.3 "Vết" view of a project and of everything: time, who, command, exit, duration; narrow by worker, words, failed; drawn by window so 10,000 lines stay smooth. Check: vitest and a picture → no overflow
- [ ] 3.4 "Mở cmd" for a worker (D5). Check: `cargo test -p pa-orchestra --test screen` → exit 0

## 4. Desk

- [ ] 4.1 The list in the engine (D6), over a restart, no item twice, gone when answered elsewhere. Check: cargo tests → exit 0
- [ ] 4.2 "Bàn trả lời" as its own place in the left bar with the count, and as a column that can stay open beside the canvas: a queue on the left, one item large with everything needed to decide; keys 1-9 choose, Enter sends, "Hỏi lại", "Để sau"; answering shows the next. Check: vitest → exit 0
- [ ] 4.3 Asking back (D7). Check: cargo tests with a blocked and with a resting asker → exit 0
- [ ] 4.4 Lavish pages (D8). Check: cargo tests for path escapes (`..`, links, drive letters, encoded), headers and types → exit 0; security review without P0/P1

## 5. Words and skills

- [ ] 5.1 Skills for all (D9); prompts of conductor, workers, omp: skills, brainstorm through the desk, lavish block, no window. The rule that a conductor hands everything on in its first answer stays. Check: prompt and process tests → exit 0

## 6. Keep and remove

- [ ] 6.1 Placeholder card at rest; bin in the tile header; undo 10 s; "Dọn thợ đã xong" (D10). Never removes a worktree with uncommitted or unmerged work. Check: cargo and vitest → exit 0

## 7. Proof

- [ ] 7.1 One run against the mock API through the real binary: 3 projects, 6 workers of which 4 ask, 1 lavish page, 1 written A/B, a message to every conductor; all conductors answer, the desk holds all, a restart loses nothing. Check: the script's exit code 0
- [ ] 7.2 Weight before and after: idle and busy CPU, RAM, time to draw; not more than 10 % worse. Numbers here
- [ ] 7.3 Pictures at 375, 768, 1440, 1920 of canvas, desk, trace; looked at, faults fixed, looked at again
- [ ] 7.4 Reviews by fresh subagents (Rust, React, security, reviewer); P0/P1 fixed and tested
