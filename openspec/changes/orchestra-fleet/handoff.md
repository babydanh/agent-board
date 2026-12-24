# Handoff: orchestra-fleet

Branch `cloud/danh-orchestra-fleet`, base `5a51b840`. Nothing was pushed and no PR was opened
(GOAL.md forbids it). The home machine fetches these commits.

## Goal

Carry out the whole OpenSpec change `orchestra-fleet` (approved 2026-12-25).

## State per task

Every task of `tasks.md` is ticked with its "Done:" line, groups 0 to 6.2. Of 6.3 only the
Windows installer is left to the home machine (no webkit and no Windows here).

## Commits

`git log --oneline 5a51b840..HEAD`. One or more per task, then the review fixes:
`8fc2f4f2`, `44a0bd81`, `19f4a3ad`, `80b64e4a`, `3e11a1a1`, `7c4daf21`.

## Final check

Run on `7c4daf21` and again on the last commit (which only changes files under `openspec/`).
All exit 0.

| Command | Result |
| --- | --- |
| `cargo fmt --check` | exit 0 |
| `cargo clippy -p <pa-orchestra, pa-os, pa-server, pa-services> --all-targets -- -D warnings` | exit 0 |
| `cargo test -p pa-domain` | 675 passed, 0 failed |
| `cargo test -p pa-os` | 122 passed, 0 failed, 1 ignored |
| `cargo test -p pa-services` | 709 passed, 0 failed, 1 ignored |
| `cargo test -p pa-orchestra` | 143 passed, 0 failed, 5 ignored |
| `cargo test -p pa-server` | 388 passed, 0 failed, 1 ignored |
| `tsc -b`, `eslint src test` (in `webview-ui`) | exit 0 |
| `vitest run` (in `webview-ui`) | 178 files, 2060 tests passed |
| `npm run build:webview` | exit 0 |
| `openspec validate orchestra-fleet --strict` | exit 0 |
| `node --test fleet/cloud-giao.test.mjs` | 7 passed |

## Reviews

A general reviewer, the React reviewer and the security reviewer saw the final diff. Their first
passes found P1 and P2 faults (remote stop, the press, machine addresses in errors, typing into a
shell, secret files in the tree, motion, dialogs); all were fixed and seen again. Last verdicts: no
open P0-P2, "may merge" from all three.

Checked besides: Claude Code 2.1.354 with the app's `ask` rules and a fake API sends a permission
request for both `SendMessage` and `Workflow`, so the gate on them is reached.

## Screenshots

Taken with headless Chromium against a fake API and fake machines, then opened and looked at:
canvas, plan, text page, new session, clean-up, settings and git tree at 1440, 768 and 375 (canvas
also as cards at 1440 and 375), and a leaf's diff at 1440. The banner "Đang kết nối lại…" comes from
the launcher running without the Board process; on narrow widths it lies over the "+" button. At 375
the opened "Máy" panel covers the top of the canvas until it is closed. The git tree at 375 runs
under the composer but scrolls clear of it (measured: lowest row 552 px, composer at 572 px).
Reduced motion was measured, not pictured. The web code did not change after `8fc2f4f2`.

Compared with the mock-up at 1440, 768 and 375 (mock pictures in `/var/tmp/orch-shots/mock/`; the
git mock at 375 was loaded at 768 and then narrowed). At 768 and 375 also:

- Canvas: the mock keeps projects and machines on screen (side panel at 768, top strip at 375); the
  app has the "Máy" button, and at 375 a bottom tab bar instead of the left rail.
- Plan: full-height drawer at 768 and bottom sheet at 375 in the mock; a top panel in the app.
- Text page: two columns at 768 and one at 375 in both. Mock cards also have a face, the machine
  name, a status dot with words in a footer and the buttons there; app buttons are in the header and
  there is no machine name.

Differences from the mock-up (`plan.html`), none of them a task criterion that could be read
otherwise, but the home owner should look:

- Canvas: a card tree per project, not the left-to-right flow with a merge node; no side list of
  projects; machine switches sit behind the "Máy" button.
- New session: no "Chạy ở", plain selects instead of segmented buttons, project chips without icons.
- Settings: readiness lists the two engines only (no GitHub or per-machine rows), no limits list.
- Text page: cards without the machine label of the mock.
- Git tree: much plainer drawing (no leaf colours per kind of change, no search box, no legend,
  "main" is not labelled on the trunk).
- Plan (mock: opened by sending a message, `mock/plan-1440.png` and `-375`): both show parts, machine,
  model, reason, "main is not touched" and the run/drop buttons. The app has no number or face per
  row, no close button, the button says "Chạy" without the count, and parts sharing files are one row.
  A part's model cannot be changed in the plan (the model is shown, the spec asks no more). No "✕"
  per row: one child is dropped with "Dừng" on its waiting card. The app shows more than the mock:
  the exact branch names and the text each machine will get. The mock docks the panel full height;
  at 375 it is a bottom sheet there and a top panel in the app.
- Clean-up: same two lists, ticks, sizes, reasons and "Dọn N, trả lại …" button. The app has no face
  per row, adds project and branch to each reason and a "Đóng" button, and lacks the mock's line
  "Xoá worktree và nhánh đã gộp. Lịch sử chat vẫn giữ. N con đang chạy không bị đụng."
- A stopped child's card can show the engine's English refusal text as its last line.
- Once, under load, pressing "Dừng" showed "Chưa gửi được, bấm lại nhé" (the link dropped);
  three later runs stopped the child.

## No function lost

Checked against `openspec/changes/board-canvas/inventory.md` this way:
`git diff --diff-filter=D 5a51b840..HEAD` lists no deleted file, and every removed line under
`webview-ui/src` was read: each was replaced, not dropped (one log became several logs; the
ledger tabs stay, the default tab is now "Cây"). No e2e spec names the new tab. E2E was not run.

## Spec scenarios and their tests

| Scenario | Test |
| --- | --- |
| Remote child prints | `a_part_on_another_machine_shows_its_text_and_its_end_is_told_to_the_conductor`, vitest "shows a child's lines, and a stop only for what can still run" (the page draws any child's lines; a real remote machine to the page in one run: not verified) |
| Plan with remote parts | `exactly_the_named_branches_are_pushed_and_main_is_not_touched`, `nothing_leaves_before_the_yes_and_the_yes_sends_exactly_the_plan_once` |
| Plan refused | `a_dropped_plan_starts_nothing` |
| Two parts share a file | `joined_parts_share_a_machine_in_plan_order_and_take_one_place` |
| Machine off while working | `a_machine_switched_off_finishes_what_runs_and_the_waiting_one_moves` |
| Receiver is offline | `a_message_is_delivered_once_quoted_and_only_between_children_of_one_conductor` (holds over a restart). Typing into a real remote session once it is reachable again: not verified |
| Restart during remote work | `a_restart_keeps_the_parts_and_the_text_goes_on_where_it_stopped` |
| Leftover with changes | `every_leftover_says_whether_it_may_go_and_why` |
| Leftover the app did not make | `every_leftover_says_whether_it_may_go_and_why`, `only_what_may_go_is_removed_with_its_branch` |
| Machine lost | vitest "offers to bring home what failed on another machine", `bringing_a_job_home_says_where_to_run_it` |
| Reduced motion | vitest "stands still with reduced motion or a hidden window", headless measure |
| Last child ends | `one_request_is_held_while_wanted_and_released_after` (the request is faked; the real Windows call was not run) |
| Open a change | `branches_hang_from_what_they_grew_from_with_their_files`, vitest "names the sessions of a worktree and each leaf by its file", screenshot of a leaf's diff |

## Tried and failed

- Frame criterion: with the frame limit on, even a blank page on this machine draws only
  82-85 % of frames under 20 ms. Measured with the limit off instead: 99.1 % of 12685 frames
  under 20 ms with 40 live cards, max 25.5 ms. Not measured on a real screen.
- `a_reverse_call_should_tell_node_how_long_its_key_may_be_sent_again` failed now and then. Cause:
  this VM's monotonic clock runs up to 24 ms backwards between cores, so the time left came out
  longer than the whole wait. Fixed by clamping it (`7c4daf21`); 8 runs in a row passed after.
- `fleet::cloud::tests::callers_at_the_same_time_should_share_one_account_listing` failed once in a
  full check on a loaded machine. Not reproduced in 48 further runs; cause not known.
- Some tests were written together with their code, not seen failing first (placement table,
  clean-up, mail, tree, part of SSH, most of the first and second rounds of review fixes).
- Disk `/data` had about 550 MB free at the end (below the 1 GB of GOAL.md); builds went to
  `/var/tmp`.

## Deviations and choices

- Outside the change: a clock-tick race in the fleet test was fixed (`8428c472`).
- Tests changed because behaviour changed: client log test (several logs); silent-merge tests
  (every merge asks); parts test; new-session test (account ''); plan panel test (two branches);
  motion and tree tests (review findings); the remote stop test (below).
- `a_stopped_part_is_closed_even_when_its_folder_must_stay`: one assertion turned around (a stop
  called `cleanTask`; now no `cleanTask`). Why this follows the requirement and does not weaken it:
  - Requirement (spec, "Sessions start from defaults and end cleanly"): "SHALL remove only merged
    and clean leftovers, after showing the list". The old assertion demanded a removal of an unmerged
    folder with no list. The test was written in this change (`467ecda5`), from a wrong choice of mine.
  - Checked by running `TASK_CLEAN_SCRIPT` (what that call runs) on a throwaway repository: a task
    folder with an unmerged, pushed branch and an ignored file `.env.local` printed `OK`, exit 0, and
    afterwards neither the folder nor the file existed. Restoring the assertion restores this loss.
  - What the test still guards: a stop that fails is asked again, the part ends once it works, and
    "forget" empties the list. It now also forbids any `cleanTask` on stop.
  - Cost: a stopped part's folder stays on the machine until removed from the Cloud page. If the
    owner wants it removed on stop, the requirement has to change first.
- Stopping a part no longer removes the remote folder. Stopping one part of a group that shares
  files ends the whole group, and the card says so.
- No "Chạy ở" field in the new-session form; the plan panel offers the machine.
- With "ask before splitting" off, nothing runs on another machine.
- Remote text is the transcript tail (omp remote has no stream to read). omp conductors have no
  mail tools.
- Parts move by menu, not by drag. Machine switches live with the plan feature, not `settings.rs`.
- A pending plan and the approvals are lost on a restart of the app. Remote parts are followed
  and messages delivered while the page is subscribed.
- A waiting part of a switched-off machine moves by itself (the spec asks for it), so its
  `cloud/<new machine>-…` branch was not in the list shown at the press.
- A revived part works on a `-r` branch that was not listed at the press either.
- The git tree is an orchestra feature (`tree.graph`, `tree.diff`), not `core/messages.ts`.
- 6.2 names faults only. Read here as: a session named by an id shows a short code; `**` is
  stripped from live lines; conductors outside every project are grouped by folder; usage stops
  saying "Đang đọc" after a refusal; the guard error carries its reason and uses `python3` off
  Windows. The guard error the user saw is not known.

## Open, P3 only

- A transcript line over 200 kB can shift the read offset of remote text.
- A password cut at byte 500 of a guard error could be half shown.
- Stopping a part while its plan waits leaves `planId` as it was, so `PlanPanel` does not ask for a new
  preview: one empty line shows and the first "Chạy" is refused ("Máy đã đổi từ lúc xem"), then the
  panel reads again (`webview-ui/src/company/canvas/PlanPanel.tsx:22`, add the part ids to the key).
- The machine keeper is not in this repository: that it leaves a task marked `dung` alone rests on
  the note in `fleet/cloud-giao`.

## Not verified

- Nothing was run on Windows or macOS. `awake.rs` was only compiled by clippy on Linux.
- No live SSH machine and no live cloud machine.
- `src-tauri` (`one_dialog.rs`) was not built; only the module alone was tested with rustc.
- The installer. E2E (Playwright) was not run.

## To check on Windows

1. Build `src-tauri` and the installer; open two dialogs in a row.
2. The computer stays awake while a child runs at home and sleeps after.

## To check on the Mac

1. Set `PIXEL_AGENTS_SSH_MACHINE=name=user@host`, run `cloud-giao --check` there.
2. Send one part there and one message to it.

## Before using remote parts

Copy the new `fleet/cloud-giao` to every machine (`dong-bo-cloud`): the app now types a message
only into a session that carries the `@cloud_agent` mark, and reads text with `--tail`.

## Current constraints

No change to the constraints of GOAL.md (compared).
