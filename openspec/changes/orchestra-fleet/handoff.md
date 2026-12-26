# Handoff: orchestra-fleet

Branch `cloud/danh-orchestra-fleet`, base `5a51b840`; round 2 starts after `d101b147`. Nothing was
pushed and no PR was opened (GOAL.md forbids it). The home machine fetches these commits.

## Goal

The OpenSpec change `orchestra-fleet`, round 2: the app looks and behaves like the approved mock-up
(GOAL2.md), then the follow-up files LAG, NHE, NGU, FEEDBACK, ENGINE, ENGINE2, DIEUPHOI and ORC3 of
`/data/home/orch-fleet/`.

## State per task

`tasks.md` holds the state and the command behind each tick. Left open, and why:

| Task | Why                                                                                                                                                                                                             |
| ---- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 6.3  | the Windows installer (no webkit and no Windows here)                                                                                                                                                           |
| 7.25 | WebView2 memory level: a COM call in `unsafe` code of the Windows app; `unsafe` is forbidden in the workspace and it cannot be built here                                                                       |
| 9.4  | one real `claude` run: the one the app starts on this machine is not signed in. On a signed-in machine: `PA_REAL_CLAUDE=1 cargo test -p pa-orchestra --test real_cli a_real_conductor -- --ignored --nocapture` |

## Pictures (GOAL2 item 2)

`/var/tmp/orch-shots/pairs/` on the cloud machine, 21 files, outside the repository: mock left,
app right, taken at `a053f06e`. The one later code commit (`a97ca991`) changes which rows of a
re-read clean-up list are ticked, not how anything looks. A fresh reviewer subagent that had not
written the code, given only the pairs, the task list, FEEDBACK.md, ORC3.md and a list of what is
not a design difference (sample data, camera zoom, still motion, quiet app-only controls, "▶ Chạy
thử", true wording, the mock's own faults, ORC3 changes), answered "same design" for all 21 (tenth
round). It noted, without failing a pair: the bird-house icon of the git legend sits 2-3 px high,
the crown label touches the right edge at 375, and on canvas-768 the first view cuts the right-hand
child cards.

Shooting: a fresh app per scene with `mock_api.py`, a fake instabox and seeded sessions. Headless
Chromium on this machine now and then drops every socket at once (a Node client beside it stays
connected), so a shot waits 5 s after the last drop. The drops found three real faults, now fixed:
a plan preview, the clean-up lists and their ticks did not survive a lost line.

## Commits

`git log --oneline 5a51b840..HEAD`; round 2 is `d101b147..HEAD`.

## Checks (on `a97ca991`, before group 11)

`cargo fmt --check` 0; `cargo clippy -p pa-orchestra|pa-server|pa-services|pa-os --all-targets --
-D warnings` 0; `cargo test`: pa-domain 675, pa-os 126 (1 ignored), pa-services 728 (1 ignored),
pa-orchestra 182 (6 ignored), pa-server 409 (1 ignored), 0 failed; `tsc -b` 0; `eslint src test` 0;
vitest 2200/2200; `format:check` 0; `build:webview` 0; `openspec validate orchestra-fleet --strict`
0; `node --test fleet/cloud-giao.test.mjs` 9/9.

## Consent (GOAL2 item 3)

- `exactly_the_named_branches_are_pushed_and_main_is_not_touched`
- `a_moved_part_pushes_nothing_until_its_new_branch_is_agreed_to`
- `a_revived_part_starts_nothing_until_its_r_branch_is_agreed_to_over_a_restart`
- `a_part_recorded_before_branches_were_listed_asks_first`
- `a_plan_that_waits_survives_a_restart_and_the_press_still_starts_it`

## Reviews

A general, a React and a security reviewer saw `d101b147..044d1bac`: no P0, 1 P1 and 13 P2.
Fixed in `d866ec33`, `6440127f`, `aff008de`, `97f3b835`. One P2 did not happen when measured: the
app's bare `ask` for Edit/Write does not hide the user's own path rule (Claude Code 2.1.354 reports
`userSettings` for it, and `safetyCheck` under `.git/`), so nothing was changed there.

The same three saw what came after, up to `a97ca991`. Found and fixed: a waiting plan read as
asleep once its program closed; the message box changing its addressee while one types; a failed
child hiding the conductor's own error; a preview that was not of the plan on screen could be
pressed; a re-read clean-up list ticking back what was unticked (P1) and ticking what had only been
kept (P2). Last verdicts: no open P0, P1 or P2. P3 left: a lost clean-up or sleep command's notice
is cleared when the list is read again; the message box can change its addressee while it has the
caret but no text; a tree of more than 198 files drops leaves (the server sends at most 150).

## Engine load (ENGINE.md, ENGINE2.md)

Debug engine on this machine, 4 cores.

|                                     | CPU (one core)             | read      | written  | RAM peak                    |
| ----------------------------------- | -------------------------- | --------- | -------- | --------------------------- |
| before, 160 MB ledger with a writer | 154 %                      | 585 MB/s  | 153 MB/s | 1766 MB                     |
| after, one open page, 60 s          | 1.3-5.7 % (one run 10.7 %) | 0.01 MB/s | 0        | 122-186 MB (one run 263 MB) |

- The 8 MB message of ENGINE2.md did not happen here. What was fixed on its path: the work-item
  state is not sent again unchanged, `archived` is left out when unchanged, run progress at most
  once a second. To count on Windows: log method name and byte length (never content) at the
  server's send of `pa_rpc`, for one minute.
- Readings taken before `336d75b3` were made with a page that hung; do not use them.
- `instabox`: at most once a minute for each machine (LAG.md). ENGINE.md asks once a minute for all
  machines: not done, a cloud machine's question would then wait one minute for every machine
  asked before it (13 minutes with 13 machines).
- `MALLOC_ARENA_MAX=1` is set for the engine on Linux only.
- ENGINE.md item 4: agents outside every Project now stand with their repository (`e8aeb71d`). The
  camera starting mid-canvas at 1296x839 was not reproduced here; `321868cc` may be newer than the
  build that was measured. Check on Windows.

## Cái gì tự ngủ, cái gì phải Dọn

- Tự ngủ: chương trình của con điều phối đóng sau 1 phút không có việc; phiên của đội (squad) được
  cất sau 15 phút rảnh; con đã xong gập lại thành chấm.
- Không tự ngủ: phiên Claude/omp thường và phiên herdr mở ngoài app. Phiên Claude để yên 30 phút
  hiện ở Cài đặt, "Phiên để yên lâu", người dùng tự bấm "Cho ngủ". Worktree của con đã gộp chỉ
  xoá khi bấm "Dọn".
- Chưa có "tự dọn" cho phiên herdr ngoài.

## Where round 2 put what moved

No function of `board-canvas/inventory.md` was removed. These are reached in a new place:

| Function                                                                        | Now                                                                             |
| ------------------------------------------------------------------------------- | ------------------------------------------------------------------------------- |
| Machine switches behind the "Máy" button                                        | Side panel of the canvas (projects, machines, where work runs)                  |
| Limit of parts per machine                                                      | "Cài đặt nhạc trưởng" (rail)                                                    |
| Full composer with no session chosen                                            | "Nhắn phiên khác" on the conductor's one-line box; "Nhắn nhạc trưởng" goes back |
| omp chat button in the top bar                                                  | The top bar's "⋯" menu                                                          |
| Extra pages in the rail                                                         | "Thêm" in the rail                                                              |
| "Dọn"                                                                           | Button in the top bar                                                           |
| Top bar (search, tools, roles, shortcuts) on "Chữ của mọi con" and on "Cây git" | Those pages have no top bar; press "Canvas" in the rail                         |
| Composer on "Cây git"                                                           | Shown once a session is chosen                                                  |
| Ledger tabs over the tree                                                       | The tree's "⋯" menu; the other tabs keep their tab row, with "Cây" first        |
| Ledger side panels beside the tree                                              | "⋯" then "Sổ việc"                                                              |
| Folder scope chips, refresh, close on the tree                                  | The tree's "⋯" menu                                                             |
| Repository drop-down on the tree                                                | Tabs at the top left                                                            |
| "Đọc lại cây"                                                                   | The ↻ button by the zoom buttons                                                |
| Zoom buttons on a phone                                                         | Hidden until the picture has been moved or zoomed                               |
| "N phiên nghỉ" button of a project                                              | "N phiên khác" (ORC3), ordinary sessions folded once a conductor exists         |
| "Giữ máy nhà nhẹ"                                                               | End of the settings page                                                        |
| Branch details of a picked worktree                                             | Panel at the right of the tree                                                  |
| A repository's own name in the side panel                                       | One entry per Project; the repository's frame on the canvas                     |

## Deviations and choices

- The conductor's own edits are refused for Claude Code only. omp is only told; edits through
  `Bash` are not refused.
- Conductor in a dock, extra rail pages behind "Thêm", "Dọn" in the top bar, omp chat in "⋯", at
  most 3 conductor programs, no top bar on text and git pages, zoom at 375, the plan can be closed,
  GitHub readiness means `git ls-remote` works, notifications are per browser, the side panel limit
  field is gone, no "Chưa đẩy" filter on the git tree.
- 8.8 ran the three conductors' children one conductor after another, not nine at once.
- Kept still where the mock-up moves: rings and wires (NHE.md). The mock-up's "▶ Chạy thử" is not
  in the app.
- GitHub says "kết nối được", not the mock-up's "đẩy được nhánh": only the origin's answer is checked.
- Folded sessions: a crashed or running ordinary session folds too, as ORC3 item 2 asks.
- Sign-in is checked for the program, not for the account a conductor picked.
- P3 left: `git merge-base` runs once per branch of the tree; a state change during the press can
  label a part "Bạn chọn"; two herdr sessions of one folder can share a name.
- The gh list is 100 pull requests; a branch not in a full list is asked for by name.
- "Quiet sessions" are Claude sessions only, after 30 minutes.
- Where the app's picture is not the mock's: the first view is zoomed in further (ORC3); with the
  plan open at 768 and 375 the picture is shown whole from the top, partly behind the panel; a
  waiting child's card says its first reason only (all on hover and in the panel); the unread mail
  count is on hover of the model name; a project node keeps a small muted count of who waits
  (inventory T27).

## Tried and failed

- Frame criterion with the frame limit on: a blank page here draws only 82-85 % of frames under
  20 ms, so it is measured with the limit off.
- Lost pictures and "stuck" pages: a fault of the capture script (a timeout cancelled the wrong
  call), and leftover browsers and engines of earlier runs.
- Disk ran short twice (150 MB, 327 MB); own build cache and browser profiles were removed.
  Builds ran with `CARGO_INCREMENTAL=0` and no debug info.
- Two conformance tests of work items (`WI-01`) fail with and without this change.
- Server vitest: 11 tests fail for reasons of this machine (terminal, pty, native launch) and
  `WI-01`.
- `company::runs` tests timed out now and then: their wait counted 200 naps of 25 ms, and on this
  virtual machine, whose clock steps coarsely, those can end at once (one test passed 34 of 40
  runs, before and after round 2 alike). It now waits 5 real seconds: 40 of 40.
- `pa-os` sqlite fixtures took the same folder for two tests when the clock did not move; each now
  has a number too. `pa-os` pty tests can time out when other sessions load this machine (seen once
  in 11 runs, load 6-7); unchanged by this branch.
- Some tests of round 2 were written together with their code (TC-IO-06 and 07).

## Not verified

- Nothing was run on Windows or macOS. The Windows Job Object that should end children on a forced
  kill was not run; neither was the `ps`/CIM reading of process ages there.
- No live SSH machine and no live cloud machine.
- `src-tauri` and the installer were not built. E2E (Playwright) was not run.

## To check on Windows

1. Build `src-tauri` and the installer; open two dialogs in a row.
2. The computer stays awake while a child runs at home and sleeps after.
3. Kill the app from Task Manager: no `claude` or `node` child is left.
4. Idle for 5 minutes with the window open: engine CPU, read and write as in the table above.
5. Open the app at 1296x839: the picture starts at the first project.
6. Settings, "Phiên để yên lâu": a quiet terminal session is listed and can be put to sleep.

## To check on the Mac

1. Set `PIXEL_AGENTS_SSH_MACHINE=name=user@host`, run `cloud-giao --check` there.
2. Send one part there and one message to it.
3. Force-quit the app: no child is left.

## Before using remote parts

Copy the new `fleet/cloud-giao` to every machine (`dong-bo-cloud`): the app types a message only
into a session that carries the `@cloud_agent` mark, and reads text with `--tail`.

## Current constraints

No change to the constraints of GOAL.md and GOAL2.md (compared).
