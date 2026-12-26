# Handoff: orchestra-fleet

Branch `cloud/danh-orchestra-fleet`, base `5a51b840`; round 2 starts after `d101b147`, round 3
(ORC5g, ORC5h) after `b5280252`. Nothing was pushed and no PR was opened (GOAL.md forbids it). The
home machine fetches these commits.

## Goal

Round 3: `/data/home/orch-fleet/ORC5g.md` (finish group 12) and `ORC5h.md` (12.17, a worker's first
work goes to the cloud). Rounds 1 and 2: the app looks and behaves like the approved mock-up.

## State per task

`tasks.md` holds the state and the command behind each tick. Left open, and why:

| Task          | Why                                                                                                                                                                       |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 6.3           | the Windows installer (no webkit and no Windows here)                                                                                                                     |
| 7.25          | WebView2 memory level: a COM call in `unsafe` code of the Windows app; `unsafe` is forbidden in the workspace and it cannot be built here                                 |
| 12.8          | everything built; `responsive-check` not run: `~/.omp/scripts/responsive-check.ts` is not on this machine. At home: `bun ~/.omp/scripts/responsive-check.ts <canvas url>` |
| 12.7 (ticked) | the real Claude run is for home: `cargo test -p pa-orchestra --test real -- --ignored --nocapture`                                                                        |

9.4 ran on the home machine and passed (told by the main session).

## Pictures, round 3 (against `orc5f.html`)

In `/var/tmp/orch-shots/` when this was written (outside the repository). A fresh subagent that had
not written the code compared the app (`r4`) with the mock (`m5`). Fixed after it: at 375 the cards
were about 100 px wide and unreadable (now read at 0.8 and panned); every card had a yellow edge
because the message box addresses the head (now grey). Retaken in `r5` and looked at by the writer.

Left, each with its reason:

| Difference                                                                                | Why it stays                                                                                   |
| ----------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| At 1440 and 768 the cards are small (about 144 px)                                        | 12.8 asks that the whole tree fits at open; the zoom buttons enlarge                           |
| "Tổng" is the same flat card as a project, not a tall one with a large face               | one card for every conductor, so buttons and states are the same; a tall variant was not built |
| No dimmed "Đang ngủ" workers                                                              | the seeded ones were idle, not off; an off one is the low card "Đã tắt, còn nhớ" (12.8)        |
| A "Dự án của tôi" node before "Tổng"                                                      | the project frame of the app's tree                                                            |
| "Phiên khác N" and a row of small faces                                                   | ordinary sessions folded once a conductor exists (ORC3 item 2)                                 |
| On a phone, wires and plugs down the left edge, not one bare line                         | the same wire drawing as on the desktop; not changed                                           |
| "Dự án" tag, "+" and "Giao việc" buttons, ports on the cards                              | functions of the app                                                                           |
| Wires take the family's colour with blue plugs, not grey                                  | earlier approved design                                                                        |
| On a phone the top strip scrolls sideways (p4, "0/3" cut) and has no "Tất cả dự án" title | room on 375 px                                                                                 |
| A project's folder colour differs from its face colour                                    | folder colour goes by repository, face colour by conductor                                     |

Not compared, because the seeded scene showed no running worker: worker states, "+a −b" lines,
machine chips, the side panel, motion.

## Pictures, round 2 (GOAL2 item 2): NOT MET

21 pairs in `/var/tmp/orch-shots/pairs/` (cloud machine, outside the repository), taken at
`aa9aade0`. A fresh judge subagent that had not written the code opened all 21 and answered
**"not same design" for all 21**. The round-2 verdict of 21 "same design" (at `a053f06e`) no longer
holds: the user's later files changed the design.

- Asked for after the mock-up: the "Tổng" tier and project frame (ORC5), flat faces in place of the
  mock's squares (ORC5f).
- In the app only: "⋯", search and the status dot in the top bar, "⋯" in the rail, the "Mặc định"
  model, the words sent to another machine in a plan, the list of branches under a plan.
- In the mock only: "▶ Chạy thử".
- A real gap: with work running the canvas is cut at the right at 768 and 375 on opening. The tree
  is wider since "Tổng", and the first view does not go below a zoom of 0.45 (names stay readable).

The later commits change the "Cần bạn" box, which is in none of the seven screens, and one fix:
`dd60af0f` came after the pictures: the head's empty folder `orchestra-head` showed as a repository
tab on the git page (seen in the git pairs) and as a folder for a new session.

Shooting: a fresh app per scene with `mock_api.py`, a fake instabox and seeded sessions.

## Commits

`git log --oneline 5a51b840..HEAD`; round 2 is `d101b147..HEAD`.

## Checks

The commands, exit codes and counts of the run on the last commit are in
`/data/home/orch-fleet/ORC5.done`.

## Consent (GOAL2 item 3)

- `exactly_the_named_branches_are_pushed_and_main_is_not_touched`
- `a_moved_part_pushes_nothing_until_its_new_branch_is_agreed_to`
- `a_revived_part_starts_nothing_until_its_r_branch_is_agreed_to_over_a_restart`
- `a_part_recorded_before_branches_were_listed_asks_first`
- `a_plan_that_waits_survives_a_restart_and_the_press_still_starts_it`

## Reviews

Round 3: general, React and security reviewers saw the diff since `b5280252`; their P1 and P2 were
fixed and re-checked. The verdicts on the last commits are in `/data/home/orch-fleet/ORC5.done`.

Left, P3: the "Cần bạn" send button stays enabled while waiting and the form clears text typed
meanwhile (`NeedsPage.tsx`); heavy-work waits count the project's own jobs; a held answer is lost on
"too many"; twins are not merged on the needs page; the head's tool buttons overflow on a phone; a
checker's read-only rule cannot be enforced on a cloud machine; a reopened `cloud-giao --session`
takes a folder by its name alone; a part that fails because the one before it did can leave that
one's folder off the clean-up list; a cloud job stopped and then spoken to before the next look
(about 20 s) can stay open there (from before this round).

For the user to decide: "Theo đề xuất hết" guards merge, push, deploy, delete, secrets, money and
scope with a word list. A dangerous question worded otherwise can still be in the list, which is
read and pressed once more before anything is sent. The spec says such things are answered one by
one.

P3 left: closing the app while a project answers can end its report as "Bị dừng trước khi báo"; a
lost clean-up or sleep command's notice is cleared when the list is read again; the message box can
change its addressee while it has the caret but no text; a tree of more than 198 files drops
leaves.

## Workers and the head (ORC5, group 12)

Done: one head "Tổng", several apps to a project, work handed down and reported up, workers that are
resumed, words forbidden by the user, no work lost, the user reads and edits notebooks. In part: a
second worker goes once merged, a repeated question shows once, suggested answers, a worker is told
the user's role file.

Since round 3 a worker goes back to its cloud machine, and memory has its four tiers. Narrow starts
deny the Skill tool instead of all commands, so `/compact` works (checked with claude 2.1.354 against
the mock API; two `--disallowed-tools` flags on one line add up).

`fleet/cloud-giao` changed: run `dong-bo-cloud` before using remote parts.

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

No change to the constraints of GOAL.md, ORC5g.md and ORC5h.md (compared).
