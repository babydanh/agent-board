# Handoff: lane A (F1, F3, F4, F8)

Branch `cloud/danh-orchestra-seam`, after tag `orchestra-seam-done`. Not pushed, no PR.
No session file for another CLI: nothing is left half done.

## Goal and state

Section 2 of `tasks.md` is done. Constraints of the task: không đổi (đã so).

## Commits

| Commit | What |
| --- | --- |
| 7fd55dac | F1 jobs in their own worktrees, merge rule |
| f7a0f063 | F1 changes of a job (server) |
| cd6c2561 | F1 "Thay đổi" tab |
| 187462a2 | F1 test with the real CLI |
| d88b2b86 | F3, F4 in pa-orchestra |
| 87dede36 | F3 engines list, F4 accounts (server) |
| e4ac67c9 | F3, F4 page |
| 5fcb23c6 | F8 server |
| 58238a5f | F8 page |
| 047eb23a | Review findings |

## Checks (on 047eb23a)

| Command | Exit |
| --- | --- |
| `cargo fmt --check` | 0 |
| `cargo clippy -p pa-orchestra -p pa-server --all-targets -- -D warnings` | 0 |
| `cargo test -p pa-orchestra -p pa-server` | 0 |
| `tsc -b` (webview-ui) | 0 |
| `eslint .` (webview-ui) | 0 |
| `vitest run` (webview-ui): 151 files, 1905 tests | 0 |
| `npm run build:webview` | 0 |

Real tools against `orchestra-app/tools/mock_api.py`, temp homes, dummy key (`--ignored` tests of
`pa-orchestra/tests/real_cli.rs`):

- omp 18.11.2, subagent's push asks and the answer reaches it: passed after the review fixes.
- claude CLI, worktree job merged back without a question, and subagent's push asks: passed after
  F1, not run again since F3 (the Claude command line changed only by the account variable).

## Review

One reviewer and one security reviewer on the lane's diff. Both said "blocked"; every P1, P2 and
P3 was fixed in 047eb23a with a test seen red first. Nobody has reviewed 047eb23a itself.

## Choices and deviations

- omp jobs have no worktree: they share the project folder (the page says so).
- omp: only reading/editing tools run unasked. `eval`, `ssh`, `debug`, `browser`, writes to
  `xyz://` addresses and unknown tools always ask, so an omp conductor asks more than a Claude one.
- omp's tool timeout is raised to 24 h for that session (for all its extensions), so that a
  question can wait; the app does not override omp's own approval mode.
- Accounts come from `orchestra-accounts.json` beside `orchestra.json`, written by the user:
  `[{"name": "...", "dir": "<absolute folder>"}]`. Changing account starts a new conversation.
- Merging is unasked only for `git -C <project> merge [--no-ff|--no-edit|--ff-only] <job branch>`.
- F8: what a plan calls `repo` is now the whole push address without login; a remote changed
  after the plan is refused. The machine starts from origin/main, so a branch is pushed first and
  the prompt tells the worker to merge it. Given work is kept in memory: a restart forgets it.
- F8: the machine tab shows no `tail` lines yet.

## Not verified

- Nothing ran on Windows. The page was not looked at in a browser. No real machine or InstaBox.
- The gate in subagents depends on omp loading extensions there (checked on 18.11.2 only).
- `tests/service.rs` `a_shutdown_kills_and_keeps_the_conversation` fails now and then (1 in 15):
  it looks for a grandchild right after SIGKILL, while `process.rs` waits only for the direct
  child. Older than lane A; left as it is.

## Check on Windows

- A job in a worktree: paths with backslashes and spaces, the merge line, the changes tab.
- omp: found on PATH, starts with the gate and `--config` files, a push asks.
- An account folder given as `C:\...`.
- No console window flashes for `claude --version`, git, the push.
- F8: InstaBox installed by npm is found; the push with the user's credential helper does not
  hang (no terminal prompt allowed).
