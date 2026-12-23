# Handoff: lane B (F7, F9, F6, F10, F11)

Branch `cloud/danh-orchestra-quanh`, base `bb453355` (tag orchestra-seam-done). Not pushed: this machine may not push. The home machine fetches the commits.

## Goal

Section 3 of `tasks.md`.

## State

All five features built, reviewed and fixed; section 3 ticked.

## Commits

| Commit   | What                                             |
| -------- | ------------------------------------------------ |
| 18b5a78c | F7 search over past work and the ledger (Ctrl K) |
| 4dfcefec | F9 "/" offers skills and prompts                 |
| b87a91af | F6 sessions started elsewhere; F7 searches them  |
| e0647c8e | F10 microphone                                   |
| 14a25183 | F11 read-only link                               |
| f858b472 | F11 test: reply and push arrive in either order  |
| 3a2fa398 | review fixes, server                             |
| fc9d16c8 | review fixes, page                               |

## Commands (last run, exit codes)

- `cargo fmt --check` → 0
- `cargo clippy -p pa-orchestra -p pa-server --all-targets -- -D warnings` → 0
- `cargo test -p pa-orchestra -p pa-server --no-fail-fast` → 0 (378 passed, 0 failed)
- in `webview-ui`: `tsc -b` → 0, `eslint .` → 0, `vitest run` → 0 (153 files, 1912 tests)
- `npm run build:webview` → 0

## Looked at

Headless Chromium at 1440, 768 and 375 against a mock socket kept outside the repository: search, "/", microphone, sessions, take-over form, share tab. No overflow seen. The microphone faults the React review found were reproduced there with a fake microphone before the fix and passed after it. Headless Chromium stalls now and then on this machine (renderer idle, CDP times out); scripts were rerun.

## Reviews

reviewer, react-reviewer, security-reviewer ran once each; all three said "block" on the first version. Fixed: every P1, and the P2s below that are not listed under "Left open".

## Left open (decide before release)

- P2: the shared page does not read close codes 4404 / 4410 / 4429: a viewer of an ended or full link sees "reconnecting" for ever. Needs `webview-ui/src/orchestra/client.ts` and a message in the shell (seam files, not lane B's).
- P2: take-over checks "is it running" when pressed, not when `claude --resume` starts at the first message. Needs a hook in `pa-orchestra/src/conductor.rs` (seam file).
- P2 (partly): the link's listener holds at most 256 sockets, but has no header-read timeout: idle sockets can fill the link (not the app).
- P3: a session whose first record is over 64 KB is not listed; "older" on a running session can repeat lines; full paths inside chat text are not hidden in the shared view; each viewer redacts the whole view by itself.
- No re-review after the fixes.

## Deviations

- New shared helpers `orchestra/shared/{redact,paging}.rs`, `mod shared` in `mod.rs`.
- New `Config` fields `claude_home`, `herdr`, `voice`; `Lab::with` in `tests/support/orchestra.rs`.
- No change to the contract in `core/src/orchestra.ts`.
- Plugin skills are not listed by F9; `library.read` has no preview on the page.
- omp sessions are read only; omp's `PI_CODING_AGENT_DIR` override is ignored.
- The shared view drops job tails altogether, not only secret-looking parts.
- Redaction is a guess by shape, not a promise; the share tab says so.

## Not verified

- herdr end to end (only the shape of its published replica is tested).
- A real microphone and MediaRecorder; Groq was never called.
- The link behind a real proxy (Tailscale Serve).
- Anything on Windows.
- `company::broker::tests::peers_that_drop_at_once_do_not_stop_the_accept_loop` (not lane B code) failed about one run in three here.

## Check on Windows

1. Take-over refuses a running Claude session (liveness comes from `tasklist`; no console window may flash).
2. F9 does not walk linked folders or junctions inside a project's `.claude`; a linked user skill folder still works.
3. The WebView2 asks for the microphone once and records; the text reaches the box.
4. Share: the link opens in a browser, "Tắt link" ends it, closing the app frees the port; no firewall prompt (loopback only).
5. herdr agents appear in "Phiên khác" while herdr runs.
6. Ctrl K opens the search and focus returns after closing.

## Constraints

không đổi (đã so)
