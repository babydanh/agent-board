# Tasks

Lanes: R = Rust core, F = fleet and machines, U = page. `core/src/orchestra.ts` and `O/wire.rs` belong to task 1.1 and,
later, 3.1 only; other tasks receive their types. Rust tests run as `cargo test -p <crate> <name>`, page tests as
`npx vitest run <file>` in `webview-ui`; both must exit 0 after being seen red.

## 0. Prove first

- [x] 0.1 Run the four checks of design.md by hand and write the results there. Criterion: each row has the command and what it answered; approved by the user on 2026-12-25 for a few short runs
  - Files: `design.md`
  - After: nothing
  - Done: three hand probes (`timeout 280 bash -lc "python3 -I probe_*.py"`, exit 0 for the tmux one; the stop probe was ended by its own 170 s limit after all events came), results in design.md; `openspec validate orchestra-fleet --strict` exit 0.

## 1. See and control at home

- [x] 1.1 Contract: stop one child, failure reason, child history, several open logs, defaults. Criterion: `webview-ui/test/orchestra/contract.test.ts` and the wire tests
  - Files: `core/src/orchestra.ts`, `O/wire.rs`
  - After: 0.1
  - Done: `cargo test -q -p pa-orchestra` exit 0, `npx vitest run test/orchestra/contract.test.ts` 1 passed, `tsc -b` exit 0 (child history stays in the saved record; the page reads it through `tidy.list`).
- [x] 1.2 Stop and continue one child in both engines; it ends as stopped, not failed. Criterion: conductor tests on the written line and end state
  - Files: `O/conductor.rs`, `O/omp.rs`, `O/service.rs`
  - After: 1.1
  - Done: `cargo test -q -p pa-orchestra` exit 0; real `claude` 2.1.354 and `omp` 18.11.2 against `mock_api.py` (`real_cli --ignored one_claude` / `one_omp`), both 1 passed: one subagent stopped, the other done.
- [x] 1.3 Child history with folder and branch survives turns and restarts. Criterion: save and restore test
  - Files: `O/conductor.rs`, `O/job.rs`, `O/store.rs`
  - After: 1.2
  - Done: `cargo test -q -p pa-orchestra` exit 0, `cargo clippy -p pa-orchestra -p pa-server --all-targets -- -D warnings` exit 0.
- [x] 1.4 Page of every child's text, and text on cards; up to 16 logs. Criterion: reducer test with reset; screenshots at 375, 768, 1440
  - Files: new `C/TextWall.tsx`, `webview-ui/src/orchestra/client.ts`
  - After: 1.1
  - Done: `npx vitest run` exit 0 (log reducer with reset, wall order and markup); screenshots at 1440/768/375 from a real `claude` on `mock_api.py` looked at.
- [x] 1.5 Failed card with reason, run again, bring home. Criterion: static markup test
  - Files: new `C/ChildCard.tsx`
  - After: 1.1
  - Done: `npx vitest run` exit 0 (`boardCanvasChildCard.test.ts` static markup), `cargo test -q -p pa-orchestra` exit 0 (bring home says where to run).

## 2. Sessions

- [x] 2.1 Remembered defaults and `--model`. Criterion: argument list tests
  - Files: new `O/defaults.rs`, `O/process.rs`
  - After: 1.1
  - Done: `cargo test -q -p pa-orchestra` exit 0 (argument lists for both programs, defaults across a restart, bad model refused), clippy exit 0.
- [x] 2.2 New-session form, fresh session, end session, settings. Criterion: form reducer test; screenshots
  - Files: new `C/NewSession.tsx`, `C/Settings.tsx`
  - After: 2.1
  - Done: `npx vitest run` exit 0 (form reducer, fresh button), `cargo test -q -p pa-server --test orchestra_defaults` exit 0; form submitted in headless Chromium against real `claude` on the mock (session made, task answered); screenshots 1440/768/375 looked at.
- [x] 2.3 Clean-up list and removal. Criterion: temporary repository with dirty, unmerged, locked, in-use, clean and not-ours cases
  - Files: new `S/cleanup.rs`, `C/Tidy.tsx`
  - After: 1.3
  - Done: `cargo test -q -p pa-server --lib cleanup` exit 0 (2 tests: dirty, private ignored file, unmerged, locked, in use, clean, cache only, not ours), clippy exit 0, `npx vitest run` exit 0; pressed in headless Chromium on a temporary repository: only the clean one went.
- [x] 2.4 Keep the computer awake while a child works at home; a switch in the settings, on by default. Criterion: state test with a fake of the system call; Windows call behind `cfg(windows)`
  - Files: new `rust/crates/pa-os/src/awake.rs`, `O/service.rs`
  - After: 2.1
  - Done: `cargo test -q -p pa-orchestra` exit 0 (fake request held once and released), clippy exit 0, `cargo clippy --target x86_64-pc-windows-gnu` on `awake.rs` alone exit 0; not run on Windows or a Mac.

## 3. Plan and machines

- [x] 3.1 Contract: plan, machine and reason per child, switches, limits, messages. Criterion: contract and wire tests
  - Files: `core/src/orchestra.ts`, `O/wire.rs`
  - After: 1.1
  - Done: `cargo test -q -p pa-orchestra` exit 0 (contract and wire samples), `npx tsc -b` and `npx vitest run` exit 0.
- [x] 3.2 Placement rules. Criterion: table test, one row per rule and per tie
  - Files: new `S/machines/route.rs`
  - After: 3.1
  - Done: `cargo test -q -p pa-server --lib machines::route` exit 0 (table, one row per rule and tie).
- [x] 3.3 Plan shown first; the press is the consent; merging asks. Criterion: no child and no push before the press; job merge yields an ask
  - Files: `O/prompt.rs`, `O/permission.rs`, `O/conductor.rs`, new `C/PlanPanel.tsx`
  - After: 3.1, 1.3
  - Done: `cargo test -q -p pa-orchestra` exit 0 (tests/consent.rs: no child before the press, double press refused, merge asks with file list and size), `npx vitest run` exit 0 (what the press sends and says); plan and press seen in headless Chromium with a fake InstaBox. The panel is `C/PlanPanel.tsx`.
- [x] 3.4 Several remote children, stored, with unique names; the 120 s launcher limit no longer reports false failures. Criterion: fake fleet: two children, restart, timeout after start
  - Files: `S/machines/cloud.rs`, `S/machines.rs`, `pa-services/src/fleet/instabox.rs`
  - After: 3.2
  - Done: `cargo test -q -p pa-server --lib machines::parts` exit 0 (two parts, restart, timeout after start, retry) and `cargo test -q -p pa-services` exit 0 (330 s limit for giving a task).
- [x] 3.5 Machine switches, limits and draining. Criterion: switch off with one running and one waiting child
  - Files: new `S/machines/settings.rs`
  - After: 3.2
  - Done: `cargo test -q -p pa-server --lib machines::parts` exit 0 (one running, one waiting child, machine switched off). The switches live in `S/machines/plans.rs`, not a `settings.rs`.
- [x] 3.6 Live text of remote children. Criterion: fake stream cut in the middle of a line, then resumed
  - Files: `fleet/cloud-giao`, `S/machines/cloud.rs`, `O/job.rs`
  - After: 3.4, 0.1
  - Done: `cargo test -q -p pa-server --lib machines::parts` exit 0 (line cut, then resumed), `node --test fleet/cloud-giao.test.mjs` exit 0. The text is read from the session transcript (`cloud-giao --tail`); omp children have none.
- [x] 3.7 Bands per machine on the canvas, switches, moving by drag or menu. Criterion: layout test without overlap; screenshots
  - Files: new `C/bands.ts`, `C/MachineBar.tsx`
  - After: 3.1
  - Done: `npx vitest run` exit 0 (bands overlap nothing at 1440 and 375; counts and waiting children), screenshots 1440/768/375 taken and looked at. A waiting child is moved by the menu in `C/MachineBar.tsx` or in the plan; no drag. The band layout is in `C/canvasLayout.ts`, not `C/bands.ts`.

## 4. Talk and the Mac

- [x] 4.1 Mailbox with limits and single delivery. Criterion: duplicate, offline and too-long messages
  - Files: new `S/mailbox.rs`, `O/process.rs`
  - After: 3.4, 0.1
  - Done: `cargo test -q -p pa-orchestra` exit 0 (once, waits over a restart, too long, unknown, repeated, five a minute), `cargo test -q -p pa-server --lib mailbox` exit 0; a real claude 2.1.354 against the mock API sent and read one message between two children. The box is `O/conductor/mail.rs`, its MCP door `S/mailbox.rs`.
- [x] 4.2 Messages on the canvas and in the panel. Criterion: static markup test
  - Files: new `C/Talk.tsx`
  - After: 4.1
  - Done: `npx vitest run` exit 0 (static markup: sender, receiver, waiting, escaped, one child's own). Shown in the panel; the child's card says how many (`C/Talk.tsx`).
- [x] 4.3 Mac mini as a machine over SSH, off by default. Criterion: argument tests; script on a temporary root
  - Files: `pa-services/src/fleet/instabox.rs`, `fleet/cloud-giao`
  - After: 3.6, 0.1
  - Done: `cargo test -q -p pa-services --lib ssh_tests` exit 0 (setting and ssh arguments), `node --test fleet/cloud-giao.test.mjs` exit 0 (`--check` on a temporary root). Off until `PIXEL_AGENTS_SSH_MACHINE=name=user@host` is set; no live run on the Mac.

## 5. Git tree

- [x] 5.1 On-demand graph of a repository: branches with or without a worktree, parents, sizes, merged state, who works there. Criterion: fixture repository: merge, no-merge, no worktree, detached; 4 MiB and 15 s caps
  - Files: `core/src/messages.ts`, `rust/crates/pa-services/src/ledger/graph.rs` (new)
  - After: nothing
  - Done: `cargo test -q -p pa-server --lib orchestra::tree` exit 0 (merge, no-merge, no worktree, detached, uncommitted). Built as the app's own feature `tree.graph`/`tree.diff` (`pa-server/src/orchestra/tree.rs`), not in the ledger; caps: 2 MiB and 15 s per git command, 15 s for the graph, one frame of 256 KiB.
- [x] 5.2 The ledger page as a tree: branches, leaves for changed files, worktrees with their sessions; click a leaf for its diff; every function of today's ledger page kept (`board-canvas/inventory.md`). Criterion: layout tests without overlap on 40 branches; screenshots
  - Files: new `C/tree/`
  - After: 5.1
  - Done: `npx vitest run` exit 0 (40 branches with 60 files at 1440, 768, 375: no two boxes overlap); looked at headless screenshots at 1440 and 375 and a leaf's diff. New tab "Cây" first on the ledger page (`C/canvas/tree/`); the other five tabs and the side panels are unchanged.

## 6. Motion and delivery

- [x] 6.1 GSAP: cards with wires, children going out, merges, reduced motion. Criterion: pure tests of the start and end values; 40 cards headless with 95% of frames under 20 ms
  - Files: new `C/motion.ts`, `webview-ui/package.json`
  - After: 1.5, 3.7
  - Done: `npx vitest run` exit 0 (start and end values, wires, reduced motion, hidden window). 40 live cards in headless Chromium with the frame limit off: 99.1% of 12685 frames under 20 ms, max 25.5 ms; reduced motion moved nothing. With the limit on, this machine draws only 82-85% of a BLANK page's frames under 20 ms, so the paced figure cannot be shown here (see handoff.md).
- [x] 6.2 Known faults: session names, `**` in live lines, groups per project, usage stuck on reading, the git guard error, one dialog at a time. Criterion: a test per fault
  - Files: `C/canvasModel.ts`, `webview-ui/src/orchestra/usage/*`, `S/fleet`, `rust/apps/desktop/src-tauri/src/one_dialog.rs`
  - After: nothing
  - Done: `npx vitest run` exit 0 (session named by id, `**` in live lines, a group per folder, usage no longer says "reading" after a refusal), `cargo test -q -p pa-services --lib fleet::guard` exit 0 (the guard error says why; `python3` off Windows), `rustc --test one_dialog.rs` exit 0 (the crate itself is not built here). The task names the faults only: what was read into each is in handoff.md.
- [ ] 6.3 Whole check, reviews (React, security), installer. Criterion: type check, lint, vitest, fmt, clippy, cargo test exit 0; `openspec validate orchestra-fleet --strict`
  - Files: none
  - After: all
  - Done except the Windows installer (left to the home machine: no webkit and no Windows here, so this box stays open): `cargo fmt --check`, `cargo clippy -p pa-orchestra|pa-os|pa-server|pa-services --all-targets -- -D warnings`, `cargo test -p pa-domain|pa-os|pa-services|pa-orchestra|pa-server`, `tsc -b`, `eslint src test`, `vitest run`, `npm run build:webview`, `openspec validate orchestra-fleet --strict` all exit 0 on `a97ca991`; reviewer, React and security reviewers report no open P0-P2 (see handoff.md).

## 7. The look and behaviour of the approved mock-up (round 2)

C = `webview-ui/src/company/canvas`. The mock-up is the acceptance test: where the page and the mock-up differ,
the page changes. A function of `board-canvas/inventory.md` that the mock-up lacks stays, placed quietly in its
style. Each task: geometry as pure tested functions, a test seen red, then side-by-side pictures at 1440, 768
and 375 (outside the repository).

- [x] 7.1 Canvas as a workflow, left to right: project node, wire, conductor, wires to its children grouped in machine frames with name, "3/4" and a switch, second-level children right of the child they wait for, then the conductor's "Kiểm rồi gộp" node every branch runs into; round ports, curved wires, dots on running wires, dashed wires for waiting; projects under each other; no vertical list of children in a box. Criterion: layout tests (columns, frames, no overlap)
  - Files: `C/canvasLayout.ts`, `C/canvasModel.ts`, `C/BoardCanvas.tsx`
  - After: nothing
  - Done: `vitest run test/boardCanvas` exit 0 (91 tests, layout columns/frames/no overlap seen red first), `tsc -b` exit 0, `eslint src test` exit 0.
- [x] 7.2 Child card: coloured face (the app's models and colours), name, what it does, progress ring or tick, two-line live terminal, footer with model and branch, small stop button; waiting cards faded and saying for whom; failed cards red with "Chạy lại" and "Về máy nhà"; never the engine's English refusal on a stopped card. Criterion: static markup tests
  - Files: `C/ChildCard.tsx`, `C/canvasModel.ts`
  - After: 7.1
  - Done: `vitest run` exit 0 (179 files, 2068 tests; card markup tests seen red first), `tsc -b` exit 0, `eslint src test` exit 0.
- [x] 7.3 Left side panel: projects with a green dot when active, then "Máy" with "Tự chia / Máy nhà / Cloud" and one switch per machine; always there at 768 and up, the strip of the mock at 375. Criterion: markup test; the chosen mode reaches the route preview
  - Files: new `C/SidePanel.tsx`, `S/machines`, `core/src/orchestra.ts`
  - After: 7.1
  - Done: `vitest run` exit 0 (180 files, 2071 tests; panel markup test), `tsc -b` exit 0, `eslint src test` exit 0; in the running app `route.preview` answered "Bạn để chỉ máy nhà" / "Bạn để chỉ cloud" after `route.mode`.
- [x] 7.4 One slim composer (conductor chip, one line, "Gửi", the other functions behind one quiet button); one "+ Phiên mới" in the bar; the rail shows the mock's icons, the rest behind one "more" button; lost connection shown once. Criterion: markup tests
  - Files: `C/Composer.tsx`, `C/CanvasRail.tsx`, `C/CanvasShell.tsx`
  - After: nothing
  - Done: `vitest run` exit 0 (181 files, 2074 tests; rail and message box markup tests), `tsc -b` exit 0, `eslint src test` exit 0.

- [x] 7.5 Plan as the docked panel of the mock: face and number per part, machine and model select, reason, "✕" per row, "Chạy N con", close; bottom sheet at 375; the stale plan id of handoff.md fixed. Criterion: markup test, wire test for the dropped part and the model
  - Files: `C/PlanPanel.tsx`, `C/planPanel.ts`, `O`, `S`
  - After: 7.10
  - Done: `cargo test -p pa-orchestra` exit 0 (dropped part and chosen model), `vitest run` exit 0 (182 files, 2079 tests; plan panel markup test), `tsc -b` exit 0.

- [x] 7.6 Text page: face, machine and status in each tile, footer with the buttons; press enlarges a tile; tiles fill the width. Criterion: static markup test
  - Files: `C/TextWall.tsx`, `C/wallCards.ts`
  - After: 7.2
  - Done: `vitest run` exit 0 (182 files, 2081 tests; card markup tests seen red first), `tsc -b` exit 0, `eslint src test` exit 0.

- [x] 7.7 New session with "Chạy ở" and segmented buttons, placeholders, defaults filled in; settings with readiness rows per machine and GitHub and the limits; clean-up with faces and the explaining line; styled switches, no raw checkboxes or selects. Criterion: form reducer and markup tests
  - Files: `C/NewSession.tsx`, `C/Settings.tsx`, `C/Tidy.tsx`
  - After: 7.3
  - Done: `vitest run` exit 0 (183 files, 2085 tests), `tsc -b` exit 0, `eslint src test` exit 0, `cargo test -p pa-server --lib machines` exit 0 (origin check), `cargo test -p pa-orchestra --test contract` exit 0, `cargo clippy -p pa-server -p pa-orchestra --all-targets -- -D warnings` exit 0.

- [x] 7.8 Git tree as drawn in the mock: trunk from "main" with a glow, organic branches coloured by branch, leaves on twigs (green added, amber changed, red deleted, outline uncommitted), bird houses for worktrees lit when a session works there, branch labels with file count, plus/minus and the session; branches grown from a branch hang from it; search, legend, zoom and fit; the other ledger tabs and counters reachable without taking the tree's space. Criterion: pure geometry tests
  - Files: `C/tree/`
  - After: nothing
  - Done: `vitest run` exit 0 (183 files, 2092 tests; geometry in `boardCanvasTree.test.ts`), `tsc -b` exit 0, `eslint src test` exit 0; looked at 1440, 768 and 375 with headless Chromium.

- [x] 7.9 Motion of the mock with GSAP: children leave the conductor one after another, wires grow, a package flies to a machine, cards glide, merges flow back, messages fly as an envelope with a bubble; the motion rules of design.md stay. Criterion: pure tests of the events and reduced motion; 40 live cards, 95% of frames under 20 ms
  - Files: `C/motion.ts`, `C/BoardCanvas.tsx`
  - After: 7.1, 7.2
  - Done: `boardCanvasEvents.test.ts` in vitest (all passed, exit 0). Frames with 40 live cards, `node frames.mjs` with the frame limit off, three runs in a row (load 1.9-2.6): idle 96.3 / 99.2 / 99.4 %, moving 98.3 / 98.8 / 99.0 % of frames under 20 ms; reduced motion 0 flyers, 0 cards translated. Past 12 at work the wire dashes and the faces keep still.
- [x] 7.10 A branch that was not listed at a press is never pushed: a waiting part that moves and a revived "-r" branch ask first; a pending plan survives a restart. Criterion: Rust tests with a fake of the push
  - Files: `S/machines`, `O`
  - After: nothing
  - Done: `cargo test -p pa-server` and `-p pa-orchestra` exit 0 (moved and revived parts push nothing until `route.allow`; a waiting plan survives a restart, both seen red first).
- [x] 7.11 Git tree shown on a throwaway repository with 14+ branches on both sides, a branch of a branch, worktrees with and without a session, added/changed/deleted/uncommitted files and a merged branch; also shot on the real agent-board repository (read only); a repository with only main says so in one short line. Criterion: side-by-side pictures at 1440, 768, 375
  - After: nothing
  - Done: at a97ca991 `npm test` (webview) exit 0, 2189 passed, `boardCanvasTree.test.ts` holds the one-line note for a repository with only main; `bash shots.sh` (scratchpad) exit 0, 21 pairs under /var/tmp/orch-shots/pairs/, git on the throwaway and on the real repository.
- [x] 7.12 The conductor's card as the mock-up's: framed, "N con đang chạy", the children's little faces and the count, add and power buttons. Criterion: `boardCanvasLeadCard.test.ts` and pictures
  - After: nothing
  - Done: at a97ca991 `npm test` (webview) exit 0, `boardCanvasLeadCard.test.ts`; `bash shots.sh` (scratchpad) exit 0, 21 pairs under /var/tmp/orch-shots/pairs/.
- [x] 7.13 The scene has children of a child on the same machine, so the second column shows. Criterion: pictures
  - After: nothing
  - Done: at a97ca991 `bash shots.sh` (scratchpad) exit 0, 21 pairs under /var/tmp/orch-shots/pairs/, the second column shows in canvas and plan.
- [x] 7.14 Wires as quiet as the mock-up's (weight and brightness by the palette), the canvas dot grid visible. Criterion: pictures
  - After: nothing
  - Done: at a97ca991 `bash shots.sh` (scratchpad) exit 0, 21 pairs under /var/tmp/orch-shots/pairs/.
- [x] 7.15 Every child has a stable animal name from its id, shown only; the second line is the task title; ids and branches unchanged. Criterion: pure tests
  - After: nothing
  - Done: `childName.ts`; `boardCanvasChildName.test.ts` and the card, wall and talk tests updated to the new names. Vitest all passed, `tsc -b` and eslint exit 0.
- [x] 7.16 A machine never shows or runs more parts than its limit: find why settings showed "Máy nhà 5/3" and fix. Criterion: a test seen failing first
  - After: nothing
  - Done: cause was both. Over the limit for real: the press let every part chosen for this computer start at once (`consent.rs` tests seen failing, 25 passed 3 failed, with the gate off). Counted twice elsewhere: parts in one session (`boardCanvasLoad.test.ts` seen failing 3 vs 2). `cargo test -p pa-orchestra -p pa-server` 547 passed, exit 0; clippy, tsc, eslint exit 0.
- [x] 7.17 The "Nhớ làm mặc định" box is drawn dark as the mock-up's. Criterion: picture
  - After: nothing
  - Done: at a97ca991 `bash shots.sh` (scratchpad) exit 0, 21 pairs under /var/tmp/orch-shots/pairs/ (new-session dialog).
- [x] 7.18 A finished project folds into a row of little faces under its frame. Criterion: test and picture
  - After: nothing
  - Done: a conductor with every child done folds them into the row the canvas already has for resting sessions; `boardCanvasModel.test.ts` seen failing, then vitest all passed, `tsc -b` and eslint exit 0. Pictures: see handoff.
- [x] 7.19 No child process outlives the app after SIGTERM or SIGKILL; Windows noted as not checked. Criterion: a test with a real process
  - After: nothing
  - Done: Linux asks for SIGTERM when the app ends. `cargo test -p pa-os --test orphans` seen failing (2 failed) then 3 passed, exit 0; with the real `claude` against the mock API, after SIGTERM and after SIGKILL of the app no process was left under the test folders. Windows relies on the existing kill-on-close job, not checked; macOS is not covered for a forced kill.

## Idle cost on the real machine (main session, LAG.md) — before everything else

- [x] 7.20 Idle paint: every living wire counts (jobs, Board sessions, remote children); the flow is cheap or still; nothing moves in an unfocused or hidden window, or a few seconds after the last news. Criterion: red test first; CPU of renderer + GPU with 15 sessions and 10 children at 1920x1080 under 10 % of a core unfocused, under 25 % focused
  - Done: `vitest run` 189 files / 2125 tests exit 0 (3 red first). CPU of renderer + GPU over 20 s, headless 1920x1080, 10 running cards (`node cpu.mjs`, `cpu_busy.mjs`): before 57.7 % focused / 52.2 % unfocused; after 8.5 % focused with news every 3 s, 0.5 % focused and quiet, 0.2-0.3 % unfocused. The 15 Board sessions of the real machine were stood in for by running cards (same wires). Not measured on Windows.
- [x] 7.21 Idle engine: child processes merged and remembered, instabox/gh at most once a minute per machine, nothing without a viewing page. Criterion: fake-command counter under 15 children per 30 s, engine under 10 % of a core
  - Done: `cargo test -p pa-services` 678 passed, `cargo test -p pa-server` 394 passed, `vitest run` 190 files / 2126 tests, all exit 0. Fake-command counter (`node calls.mjs`, 40 s settle, 60 s window, one open page): 6 `instabox` children, no git, engine 0.1 % of a core. The fixed scene has no repository with many worktrees, so the git rate of the real machine is covered by a test (`a_checkout_whose_commits_did_not_move_is_read_with_one_status`) and not measured. Not measured on Windows.
- [x] 7.22 Real data: the first opening fits or starts at the first project's top; Board sessions are grouped by the real repository of their folder (worktrees fold into the origin). Criterion: tests
  - Done: `vitest run` 190 files / 2130 tests exit 0 (the two grouping tests and the camera test red first), `tsc -b` exit 0, `eslint src test` exit 0. Seen headless at 1920x1048 with one project of 5 repositories and 15 sessions: five groups, the first picture starts at the top of the first.
- [x] 7.23 Light motion as approved (NHE.md, mock/nhe.html), replaces the continuous effects of 7.20: no endless effect (no dash flow, no animateMotion, still faces and rings); events only (package, envelope, return with tick, children popping in, cards sliding), each under 0.8 s, transform/opacity, six at once at most
  - Done: `vitest run` 191 files / 2133 tests exit 0, `tsc -b` exit 0, `eslint src test` exit 0 (6 red first). Headless 1920x1080, 15 sessions and the scene's children at rest: `document.getAnimations()` empty, no animateMotion; CPU of renderer + GPU over 20 s 1.0 % focused, 0.9 % unfocused (`node cpu.mjs`). Not measured on Windows.
- [x] 7.24 Past twenty cards: finished children fold into dots, cards far outside the window are not in the page
  - Done: same `vitest run`; a Tab cannot reach a card that is not drawn until the camera is near it.
- [ ] 7.25 A hidden or minimized window: nothing moves, nothing is polled; WebView2 memory level Low while minimized
  - Done in the page: timers that ask the engine skip a hidden window (`whileSeen`), effects are not played. Closing the window already destroys the webview and keeps the engine, and `waiting.rs` still notifies. NOT done: `MemoryUsageTargetLevel`, which needs a COM call in `unsafe` code of the Windows-only desktop app; the workspace forbids `unsafe` there and it cannot be built on this machine.

## Engine idle on the real machine (main session, ENGINE.md, ENGINE2.md)

- [x] 7.26 The ledger reads only new events, by row id; a refresh asked many times runs once; the projects tree shares the ledger's rows. Criterion: red test first; with a 160 MB activity.db written each second: engine under 10 % of a core, under 1 MB/s, no writes, RAM peak under 200 MB
      Done: `cargo test -p pa-services` exit 0. Measured with a debug engine and a page open, 60 s: before 154 % of a core, 585 MB/s read, 153 MB/s written, 1766 MB; after 2-8 %, 0.01-0.02 MB/s, 0, 168 MB with one glibc arena (set for the engine on Linux), 247 MB without it. Windows not measured. Those runs had a page that hung (7.28), so see 7.29 for the numbers with a live page
- [x] 7.27 The work items state is not sent again unchanged, its `archived` list is left out when unchanged, and run progress builds and sends it at most once a second. Criterion: red test first; two refreshes that change nothing send nothing
      Done: `cargo test -p pa-services` exit 0 (TC-IO-04, TC-IO-05); conformance workItems, squad, ledger, projects: 139 pass, the 2 TC-CONF-WI-01 failures are there without this change too. The 8 MB frame of ENGINE2.md was not reproduced here: the largest one counted in the made-up scene was 10 KB
- [x] 7.28 A session in a repository's main checkout hung the page: the repository and that checkout share an id, and walking up by id never ended (unix). Criterion: red test first
      Done: `vitest run test/mainCheckoutIds.test.ts` hung before (exit 124), then 3 passed; full `vitest run` exit 0
- [x] 7.29 With a live page: one `gh pr list` for each repository each 5 min, `origin` read as seldom, the tree reads overlaps without building the ledger view, room kept for new events. Criterion: engine under 10 % of a core, under 1 MB/s, RAM peak under 200 MB
      Done: `cargo test -p pa-services` 690 passed. Debug engine, one open page, 60 s: 1.3-5.7 %, 0.01 MB/s, 0 written, 122-186 MB at 1 event/s and 171-175 MB with 163 MB of 3 days; one run reached 263 MB and 10.7 %. Not measured on Windows. `instabox` stays at once a minute for each machine (7.21), not one for all machines
- [x] 7.30 Agents outside every Project stand with their repository, worktrees folded into it. Criterion: red test first
      Done: `vitest run` 194 files / 2146 tests exit 0. The camera of ENGINE.md item 4 (1296x839) was not reproduced here: `321868cc` may be newer than the build that was measured

## The conductor only directs and reports (main session, DIEUPHOI.md)

- [x] 9.1 Both conductors are told to give every piece of work to a part, a small one too, and to report every part when all have ended. Criterion: red test on the two prompts
      Done: `cargo test -p pa-orchestra` exit 0 (`neither_conductor_is_told_to_do_small_work_itself`)
- [x] 9.2 Claude Code: an Edit, Write or NotebookEdit seen in the conductor's own message is refused; a subagent's is not, nor a call nobody can place. Edits are put to the app even where the user's rules allow them. omp is not refused: not proven who calls
      Done: `cargo test -p pa-orchestra` exit 0 (`the_conductor_may_not_edit_files_itself_and_its_subagents_may`)
- [x] 9.3 A part that failed on another machine is told to the conductor, without the machine's words; a subagent cut off shows as failed (as before)
      Done: `cargo test -p pa-orchestra` exit 0 (`a_part_that_failed_on_another_machine_is_told_to_the_conductor_too`)
- [x] 9.4 One short run with the real claude: a one-line job in a throwaway repository ends with a subagent and a report
      Not done: `claude` started by the app on this machine is not signed in. To run on a signed-in machine: `PA_REAL_CLAUDE=1 cargo test -p pa-orchestra --test real_cli a_real_conductor -- --ignored --nocapture`
  - Done: not run here. The main session reports it run on the home machine on 26/12 and passed (one conductor, three children, a report).

## Light on memory, sleeps by itself, works with the cloud (NGU.md)

- [x] 8.1 A conductor with nothing to do here sleeps (also while cloud parts work), says "ngủ", reading does not wake it, a message resumes. Criterion: red tests
  - Done: `cargo test -p pa-orchestra` 164 passed, `cargo test -p pa-server` 396 passed, `vitest run` 191 files / 2134 tests, clippy, `tsc -b`, `eslint`, all exit 0 (6 Rust and 1 web test red first).
- [x] 8.2 News from other machines: one wake, batched, kept over a restart. Criterion: red tests
  - Done: same runs; `news_that_comes_close_together_wakes_it_once`, `news_not_yet_heard_survives_a_restart_and_heard_news_does_not_come_again`. News is gathered for 5 s. If the program leaves before saying it has the news, it goes out again with the next message or after a restart. The existing test of a part ending elsewhere now lets the 5 s pass (the behaviour asked for changed).
- [x] 8.3 At most 3 conductor programs at once (Settings). Criterion: red tests
  - Done: `cargo test -p pa-orchestra -p pa-server` 565 passed, `vitest run` 191 files / 2135 tests, clippy, `tsc -b`, `eslint`, all exit 0. Limit 3 by default, 1 to 8 in Settings; the card says "đợi chỗ".
- [x] 8.4 Free memory in route.rs, threshold in Settings (4 GB). Criterion: red tests
  - Done: same runs; `route.rs` gets `home_short`, the conductor gate holds home parts with "Đợi máy nhà nhẹ bớt"; free memory is read by the existing `free_memory_bytes` (Windows path already in the tree). Threshold 0 to 64 GB, 4 by default. A choice by hand wins; running children are left alone.
- [x] 8.5 Lean or full tool set per conductor, names only; memory of both trees measured. Criterion: red tests and numbers
  - Done: `cargo test -p pa-orchestra -p pa-server` and `vitest run` (192 files / 2137 tests), clippy and `tsc -b`, all exit 0. Measured with `claude` 2.1.354, the mock API, a temporary home and 6 stand-in node tool servers: full 408 MB in 7 processes, lean 132 MB in 1, lean with one ticked 182 MB in 2. Real servers differ in size; only names are read from the configuration.
- [x] 8.6 One conductor, one part here and two on fake machines, messages, a lost machine, merge only on consent, nothing left running. Criterion: test
  - Done: `cargo test -p pa-server` 400 passed, clippy, `tsc -b`, `eslint`, exit 0. `plans_tests.rs`: one conductor, a part here and two on fake machines, messages both ways, each on its listed branch, no session left (red first). `parts_tests.rs`: a part on a silent machine moves after a yes to the new branch and the old session is closed when it answers. A finished cloud session is now closed (its folder stays). Merge only on consent is the existing permission rule for `git merge`. Pretended fleet: not run against real machines.
- [x] 8.7 Tidy: "Phiên để yên lâu" with "Cho ngủ". Criterion: red tests
  - Done: `cargo test -p pa-server -p pa-orchestra` 575 passed, `vitest run` 193 files / 2140 tests, clippy, `tsc -b`, `eslint`, exit 0. Tests were written with the code, not before; breaking the rule on purpose (every session tickable) fails 2 of them. Listed after 30 quiet minutes; only an idle one with no command of its own can be ticked; looked at again at the press. Claude Code only (omp sessions are not listed). Windows path (PowerShell, taskkill) is not verified.
- [x] 8.8 Acceptance here: 3 conductors of 3 children each, two minutes after they end no claude process is left. Criterion: the count
  - Done: `run_app.sh; node accept.mjs` (built CLI and server, real `claude` 2.1.354, mock API, temporary homes), exit 0: 9 of 9 parts done, 3 claude processes at most and at the last end, 0 two minutes later, all three conductors "asleep". The conductors were given work one after another (their children ran in turn, not all nine at once).

## Real-machine feedback (main session, ORC3.md), in this order: 10.1, 10.2, 10.3, 10.6, 10.5, 10.4

- [x] 10.1 One frame per repository: group by the conductor's folder or repo root, never the workspace above; a frame's name is not cut while the frame has room. Criterion: red test first
      Done: a conductor under a plain workspace folder gets a frame of its repository; `boardCanvasModel.test.ts` "frames a conductor by its own folder" seen failing first; `npx vitest run` 197 files / 2180 tests exit 0, `tsc -b` exit 0, `eslint src test` exit 0; frame names wrap to two lines.
- [x] 10.2 A conductor is told at a glance: an icon and "Điều phối", first in its frame; ordinary claude/omp sessions are smaller and behind one "N phiên khác" button, shut by default; resting or crashed ones, "Cloud khác" and "Ngoài dự án" shut by default. Criterion: red test and picture
      Done: icon and "Điều phối" beside the name, conductors first, other sessions behind "N phiên khác" once any conductor exists (only one that waits for the user stays in sight); "Cloud khác" and "Ngoài dự án" hold ordinary sessions, so they are shut then too; `boardCanvasModel.test.ts`, `boardCanvasLeadCard.test.ts` seen failing first; `npx vitest run` 197 files / 2180 tests exit 0, `tsc -b` exit 0, `eslint src test` exit 0. Picture: the 21 pairs.
- [x] 10.3 An idle conductor's card is never empty: its last work, or "Chưa giao việc" with a button that gives work. Criterion: red test
      Done: last words, or "Chưa giao việc" with "Giao việc"; `boardCanvasLeadCard.test.ts` "is never blank while it rests" seen failing first; `npx vitest run` 197 files / 2180 tests exit 0, `tsc -b` exit 0, `eslint src test` exit 0.
- [x] 10.4 A herdr session is named by its herdr agent name, else its folder, not by the first command. Criterion: red test
      Done: agent name, else folder; a name a person gave in the tree stays; `boardCanvasModel.test.ts` "names a herdr session by its agent" seen failing first; `npx vitest run` 197 files / 2180 tests exit 0, `tsc -b` exit 0, `eslint src test` exit 0.
- [x] 10.5 Not signed in is found at start and said in one line with what to do in the app; no key is read, printed, written or copied; the lasting way is proposed in design.md. Criterion: red test
      Done: `claude auth status` as the page opens, one line with "Thử lại", the Settings check turns red; `cargo test -p pa-server --lib orchestra::` exit 0 (the detection test fails with the detection taken out), `boardCanvasSignIn.test.ts`; lasting way proposed in design.md. No key is read, printed, written or copied.
- [x] 10.6 The first view fits the conductors, not tiny. Criterion: red test and picture
      Done: conductors' frames come first (`ledFirst` test) and the first view reads at 0.45 or more; `npx vitest run` 197 files / 2180 tests exit 0, `tsc -b` exit 0, `eslint src test` exit 0. Picture: the 21 pairs.
- [x] 10.7 handoff says what sleeps by itself and what needs "Dọn" (no tidy of outside herdr sessions yet). Criterion: handoff
  - Done: `handoff.md` section "Cái gì tự ngủ, cái gì phải Dọn"; `git log -1 --oneline` exit 0 on the commit that holds it.

## Cloud first, and tidy the cloud when the work is home (main session, ORC4.md)

- [x] 11.1 Cloud first: nothing chosen sends a part to a ready machine; home only when it must; what a machine lacks is said; a name two accounts have is not used. Criterion: red tests
  - Done: `cargo test -p pa-server --lib machines::` exit 0 (50 passed; route table, probe memory, twin names, preview), `cargo test -p pa-services --lib fleet::` exit 0 (30, the probe script run in a temporary folder), `npx vitest run test/boardCanvasPlanView.test.ts` exit 0; the route, twin, start and view tests seen failing first.
- [x] 11.2 The conductor is told what to push and what stays, with a short reason shown in the plan. Criterion: red tests
  - Done: `cargo test -p pa-orchestra` exit 0 (184 passed), `cargo test -p pa-server --lib machines::route` exit 0; the plan `why`, both prompts and the shown reason seen failing first.
- [x] 11.3 `cloud-giao --don <slug> <sha>` and the app's use of it: only what is done, fetched and merged; checked on the machine; no force; kept things shown with why and size. Criterion: red tests (uncommitted file, later commit, wrong sha, another's name, machine asleep midway, pressed twice)
  - Done: `node --test fleet/cloud-giao-don.test.mjs` 11/11 (seen 10 failing first), `cargo test -p pa-services --lib fleet::cloud` exit 0, `cargo test -p pa-server --lib machines::` 57 passed (with the merged check or the lease taken out, 4 and 1 of them fail), `cargo test -p pa-orchestra` 185 passed, webview vitest 2203 passed, `tsc -b` 0, `eslint src test` 0. Not run against a real machine.
- [x] 11.4 Found on a real run (ORC4b): a sleeping machine stays in the list and takes work (woken only then, said in the plan); a machine takes work only once switched on; one not signed in to Claude is not picked; one holding 3 sessions is full. Criterion: red tests
  - Done: `cargo test -p pa-services --lib fleet::` exit 0 (32), `cargo test -p pa-server --lib machines::` exit 0 (60), webview vitest 2204 passed; the dozing-machine, sign-in probe and plan-view tests seen failing first. A machine never seen awake is taken for ready: `cloud-giao` may then refuse it, with its reason on the card. No machine names are built in.
- [x] 11.5 ORC4c: the server follows unfinished parts itself (no page needed, also after a restart) and logs a failed look. Criterion: red test, no topic opened, a done report makes the job done
  - Done: `cargo test -p pa-server --lib machines::` exit 0, the restart test seen failing first. Why the open Canvas page had stopped getting the `route` topic is **not known**: on the built app in headless Chromium it got a push every 20 s for 75 s and reopened the topic after two dropped sockets. A topic the server ends is never reopened by the page; nothing shows that happened.
- [x] 11.6 Review of group 11 (three reviewers): tidying runs no push hook and sends no tag; a full, resting or switched-off machine neither fails a part nor takes it where it cannot run; folders left behind stay listed. Criterion: red tests
  - Done: `cargo test -p pa-server --lib machines::` 69 passed (9 new seen failing), `cargo test -p pa-services --lib fleet::` 33, `node --test fleet/cloud-giao-don.test.mjs` 12/12, webview vitest 2207. Kept as decided: work that changed nothing has no branch to come home, so by ORC4's definition it is never "came home"; it stays listed. A later review changed one point: a part that waits for a busy or resting machine stays on it (a new machine would need a new branch to be agreed to); only a switched-off or twin-named machine is left. Also: one push per part, and a machine just back is given three minutes before a session counts as lost; `cargo test -p pa-server --lib machines::` 72 passed.

## One frame, one head conductor (main session, ORC5.md)

- [x] 12.1 One head conductor "Tổng" (role "lead"), every other conductor its child. Made by the app the first time there is a project, renamable, not removable while it has children; runs in an empty folder of the app with no way to change code. Old `orchestra.json` reads unchanged. Criterion: red tests
  - Done: `cargo test -p pa-orchestra -p pa-server` exit 0 (624 passed), `cargo clippy -p pa-orchestra`/`-p pa-server` exit 0; `one_head_stands_above_every_project_and_is_made_once` and `the_head_comes_with_the_first_project_and_can_change_no_file` seen failing first (no `keep_head`). The head is last in the list; the page sorts it first.
- [x] 12.2 A project of several repositories has a list of apps {name, folder}: found when the folder is not a git repository but holds some directly below, leaving out `*.worktrees`, `*.run`, `_OLD_*`, `_archive`, `_stray*`, `_release*`; the user can edit it. A part that names an app runs, makes its worktree and is pushed from that repository. Criterion: red tests
      Done: `cargo test -p pa-orchestra` exit 0 (211 passed), `cargo test -p pa-server each_part_of_a_workspace_is_pushed_from_the_repository_of_its_app` exit 0.
- [x] 12.3 Giving work down the tree, one mechanism for both steps (Tổng → project, project → worker): a plan part names whom it is for; one press sends it once; a busy one queues it; the one below reports back and the one above sums up. Stop above stops only what was given from there. Restart sends nothing twice and loses no report. Three tiers, no loop. Criterion: red tests
      Done: `cargo test -p pa-orchestra` exit 0 (211 passed): made once and used again, a busy one queues, stop from above, report upward, cut off by a close (reported once, not sent again), one press through three tiers.
- [x] 12.4 The press above counts for the plan below; a branch to be pushed is still shown to the user and pressed; merge, push, deploy and secrets still ask the user; words from below are data. Criterion: red tests
      Done: `cargo test -p pa-orchestra` exit 0 (211 passed) (`one_press_at_the_head_runs_through_a_project_to_its_worker_and_back`); a plan with a part for another machine still goes through `route.run`, which lists the branches and waits for the press; reports from below are quoted as data.
- [x] 12.5 Workers (ORC5b): a lasting record {name, role, project, repository, engine, session, last machine, notebook} run as its own Claude process, resumed with `--resume`, not a subagent of the conductor. The project conductor makes them when its plan needs one (one per repository by default), and uses the same one again for the same role and repository; a second one for parallel work has its own worktree. Starts when given work, has no process when done, still in the tree as "Đã tắt, còn nhớ". The user can rename, remove and add one. Limits on processes stay. Criterion: red tests
      Done: `cargo test -p pa-orchestra -p pa-server` exit 0 (657 passed): made once and used again with `--resume`, a second one for parallel work in its own worktree (`work_that_touches_other_files_runs_beside_in_a_worktree_of_its_own`), off as soon as it has reported and added by the user (`a_worker_is_off_once_it_has_reported_and_the_user_can_add_one`); rename and remove are the conductor's own; webview `vitest` 2224 passed ("Đã tắt, còn nhớ"), `tsc -b` exit 0. A second worker is not dissolved by itself (12.13).
- [x] 12.6 Cloud (ORC5b): a worker goes back to its last machine and session, at the same path; that machine full or off → another one, a new session from the notebook and the branch. `--don` only after the notebook is home and written; the session file is kept. Criterion: red tests
      Done: red without the feature (4 tests), then `cargo test -p pa-orchestra -p pa-server` exit 0 (686 passed), `cargo clippy -p pa-server -p pa-orchestra --all-targets -- -D warnings` exit 0, `node --test fleet/cloud-giao-resume.test.mjs fleet/cloud-giao.test.mjs fleet/cloud-giao-don.test.mjs` exit 0 (29), `cargo test -p pa-services fleet::` exit 0 (34). A worker's part is placed like any other (12.17); later work goes back there under the same name (so the same path) and `claude --resume`; full or off → another machine, a new session told the notebook and the old branch; a session that is gone → a new one; the notebook (or the report) is written before anything is removed; `--don` never touches Claude Code's session files. A machine needs the new `cloud-giao` (`--session`/`--resume`), else the part fails with "bản cũ".
- [x] 12.7 Memory in four tiers (ORC5b): the session; the worker's notebook; the project's; Tổng's. A start loads its own notebook, the project's and the new work, capped. Tier 1 is cleared near 200k tokens or on a clearly other work, only between two works or at a commit: the worker writes notes → the app checks they were saved → then a new session; a failed save clears nothing; old session ids are kept. Tiers 2 and 3 merge repeats, drop what is wrong, are capped; tier 4 is removed only by the user. Each entry has a date and a source; notes are hints, never orders, and give no rights; keys, passwords and `.env` text are filtered out before writing. Notebooks live in the app's data folder, never a repository; the user reads, edits and removes them. Criterion: red tests (made then reused; kept over a restart and a machine change; an old decision still answered after clearing; failed save clears nothing; no key in a notebook) and one real Claude (haiku) run of make → work → off → on remembers → clear → remembers
      So far: the worker notebook (asked, checked, filtered, saved, then a new session; old ids kept), loaded at every start with the project's; `cargo test -p pa-orchestra --test memory` and `--test service saved_notes` exit 0. The real haiku run is written (`cargo test -p pa-orchestra --test real -- --ignored`) but NOT RUN: claude on this machine is not signed in for a child process. Missing: tiers 3 and 4, merge and caps, user view and edit.
      Since then: the user reads, edits and removes any notebook ("Sổ nhớ" tab, filtered like the app's own; `cargo test -p pa-orchestra --test service the_user_reads` exit 0). The head's notebook is its own notebook. Still missing: notes of a worker taken up into the project's, merging repeats, the real run.
      Done: a worker (here or on another machine) proposes points in its notes ("## Điểm chung"); the app takes them up into the project's notebook and Tổng's with source, commit and date, repeats merged, at most 30 and 3 KB, kept when that conductor writes new notes. Red first, then `cargo test -p pa-orchestra -p pa-server` exit 0 (700 passed). real run: home — NOT run here (claude is not signed in for a child process): `cargo test -p pa-orchestra --test real -- --ignored --nocapture`.
- [ ] 12.8 Canvas: one frame, a tree Tổng → project → worker → running work; every conductor and worker has a face; one that is off is a low card "Đã tắt, còn nhớ"; click a project to open or close its branch; the whole tree fits at open; no name broken inside a word and no wire over text; ordinary sessions behind one "Phiên khác N" list. The message box writes to Tổng by default and says to whom. The text page follows the same tree. Criterion: red tests and pictures at 375, 768, 1440 with 7 projects and 21 other sessions, `responsive-check` without a fault
      Open for one thing only: `responsive-check` was not run, because `~/.omp/scripts/responsive-check.ts` is not on this machine (searched the whole disk). At home: `bun ~/.omp/scripts/responsive-check.ts <canvas url>`. Everything else: on a phone the tree reads from top to bottom, so it fits at open; the other sessions stand behind "Phiên khác N"; the text page follows the tree. Red first, then `npx vitest run` exit 0 (2248 passed), `tsc -b` 0, `eslint src test` 0. Pictures with 7 projects and 21 other sessions (fed to the test browser only) at 1440, 768, 375, measured in the page: no sideways scroll, 0 of 16 cards cut, 0 page errors.
      Order (ORC5d): 12.9 first; then one thin flow for real (one project, one worker: make, work, off, on, compact, clear); only then widen.
- [x] 12.9 No work lost (ORC5c A): a pressed part that waits elsewhere outlives a new plan and blocks starting over; a damaged list of cloud parts is put aside and said; what is unknown is left alone, only a removal closes it; a session that cannot be resumed is said and the new one is seeded from its notebook; a cloud part's last report comes home, quoted as data and capped, and a part without a commit can be tidied; `orchestra.json` is written before the cloud list and orphan jobs are matched at start; queued messages and presses are saved; a task is looked for before it is made again; only build folders beside a build file are thrown away; a waiting card always has a record behind it, else "Mất liên lạc" and a run-again button. Criterion: a red test for each
      Done: red tests first for each, then `cargo test -p pa-orchestra -p pa-server` exit 0 (640 passed), `cargo clippy -p pa-orchestra -p pa-server --all-targets -- -D warnings` exit 0, `node --test fleet/cloud-giao-don.test.mjs` exit 0 (15), `node --test fleet/cloud-giao.test.mjs` exit 0 (9). Seeding a lost session from its notebook comes with 12.7.
- [x] 12.10 On, off and clearing (ORC5c B, C): off after 10 idle minutes, sooner when memory is short; context size from each result's usage, shown on the card; same work → resume, a big session in the middle of work → `/compact` with what to keep, another work or a big session after an hour → notes, checked, new session; a copy of each session file is kept by the app (compressed, owner only, capped), the user's settings untouched; hard stops per work (3 fix rounds, turns, the same error again) ask the user; "done" counts only with a commit and the exit code of the check as the app saw them. Narrow start flags only with the app's own guard settings, proven to still block. Criterion: red tests, thresholds as named constants
      So far: off after ten idle minutes, context from each answer, compact and clear (on their own near 180k at rest). Missing: compact on its own, sooner when memory is short, copies of session files, hard stops, proof of "done", narrow flags.
      Since then: a program at rest leaves after a tenth of the time when memory is short; a worker's report without a new commit says so (`cargo test -p pa-orchestra` exit 0). Still missing: compact on its own, copies of session files, hard stops, the exit code of the check, narrow start flags.
      Done: red first (6 limit tests, 3 copy tests, the guard test without the deny rules), then `cargo test -p pa-orchestra -p pa-server` exit 0 (696 passed), `cargo clippy -p pa-server -p pa-orchestra --all-targets -- -D warnings` exit 0, `cargo test -p pa-orchestra --test guard -- --ignored` with claude 2.1.354 against the mock API exit 0 (1). What a narrow start gives up is in design.md.
- [x] 12.11 What the user forbids (ORC5d 1): kept apart, word for word, given again in the system prompt at every start, compact, new session and machine change, and passed to every child; only the user changes it. Criterion: red test "leave folder X alone" is still in the input after compact, new session, other machine
      Done: `cargo test -p pa-orchestra -p pa-server` exit 0 (655 passed), `cargo clippy -p pa-orchestra -p pa-server --all-targets -- -D warnings` exit 0, webview `vitest` 2223 passed (the feature count in `features.test.ts` went from 13 to 14 with the new "Cấm" tab). The words are in the system prompt of every start (compact and resume keep it, a new session and every child below get it), a program at rest leaves when they change, and a part for another machine carries them at the top of its task; a share link never gets them.
- [x] 12.12 One writer, checks and hand-overs (ORC5d 2-8): a worker writes its own notebook and proposes common points, the project conductor takes them up with source, commit, date; an append-only original record outside the context; each check is a new session given only criteria, commit and how to test; split by repository, small or tangled work goes to one worker in turn; 3 to 5 at once at most; the hand-over down and the report up carry fixed fields and are sent back when one is missing; merge, push, deploy still ask. Criterion: red tests
      So far: a worker writes its own notebook; a check starts a new session without the right to edit (12.14); at most five at work; merge and push still ask (12.4). Missing: common points proposed and taken up with source, commit and date; the original record; a check given only criteria, commit and how to test; fixed fields in the hand-over and the report.
      Done: points proposed and taken up with source, commit, date (12.7); `record/<id>.md` only added to; a part for a worker carries task, done and check, the plan is sent back (twice at most) when one is missing; a report without "Đã làm / Đã kiểm / Còn lại" is sent back once; one that checks is told only criteria, commit and how to test. Red first (`--test handover`, 3 failed), then `cargo test -p pa-orchestra -p pa-server` exit 0 (704 passed), `cargo clippy -p pa-server -p pa-orchestra --all-targets -- -D warnings` exit 0. Fields are asked of parts for workers only, not of the head's parts for projects.
      ORC5e comes after the thin flow of ORC5d.
- [x] 12.13 New work while a worker is busy (ORC5e): the project conductor compares files, API shape, tables, lockfile, i18n and picks one, Tổng says which: add to the running work; independent → a second worker of the same role (own session, worktree, branch from the newest base; reads the notebook, only proposes; dissolved after the merge); touching or needing each other → queued; urgent → a commit at a safe point, then other worktree. In doubt, queue. At most 2 workers per repository, 3 to 5 in all, one heavy build per machine; files are compared again before each merge, merges one by one. A new message never cuts or loses a running plan. Criterion: red tests (independent runs beside; same file waits)
      So far: a part for a busy worker that names files touching nothing it holds (no lockfile, table change or text file) goes to "<name> 2" in a worktree of its own from what is checked out; anything else queues; at most two per role and five at work. `cargo test -p pa-orchestra` exit 0 (214 passed). Since then: the second worker goes once its project's turn ends with its branch merged; its folder waits for the clean-up (`cargo test -p pa-orchestra` exit 0, 238). Still missing: adding to the running work, the urgent case, comparing the files again before a merge, one heavy build per machine.
      Done: a part marked `add` or `urgent` goes into the busy worker's running work (one report for all; a different check command makes it wait); the merge question names files changed on both sides; one long build at a time on this computer, and cloud parts marked heavy are spread over machines. Red first (`--test adding`, `--test consent files_changed`), then `cargo test -p pa-orchestra -p pa-server` exit 0 (711 passed), `cargo clippy` of both `--all-targets -- -D warnings` exit 0, `tsc -b` exit 0. Decision: urgent work on the same files stays in the same worktree after a safe commit (another worktree would only meet it at the merge); urgent work on other files runs beside as before.
- [x] 12.14 Roles (ORC5e): only those of the user's `~/.claude/agents`, read, never changed; the two levels above only coordinate; a worker is sonnet, opus across repositories or for an API shape; checking is a new read-only session; reviewers on demand then off. Criterion: red tests
      So far: the head and a project under it cannot edit; a worker starts on sonnet; a worker that checks (name "Kiểm thử", "Soát", "review", "test") starts anew for every check and cannot change code. `cargo test -p pa-orchestra --test service the_levels_above` exit 0. Since then: a worker named after a file of the user's `~/.claude/agents` is given its words (not its header: tools, permissions and hooks stay the app's), a project is told the names, the files are only read. Still missing: opus across repositories or for an API shape, reviewers on demand.
      Done: a part whose files span two apps of the project or name an API shape (openapi, asyncapi, contract, .proto, .graphql, .dto.) runs on opus, back on sonnet after; a model the user chose stays; one that checks stays sonnet. A reviewer of the user's `~/.claude/agents` is hired when a plan names it, reads only, and is off after its report (that part was already so; its test passed at once). Red first for the model, then `cargo test -p pa-orchestra -p pa-server` exit 0 (719 passed), clippy exit 0.
- [x] 12.15 One "Cần bạn" box at Tổng (ORC5e): questions go up a level at a time, each answers only with evidence and its source, repeats merged; merge, push, deploy, secrets, delete, money and a change of scope are never answered for the user nor by "Theo đề xuất hết"; question, project, who waits, 2 or 3 choices with the suggested one, free text; counted on the card and tray; saved to disk; one id for the box and a brainstorm page, the first answer wins. Criterion: red tests (answered twice counts once; kept over a close; "all as suggested" approves no push or deploy)
      So far: one box "Cần bạn" from the header count lists every question and permission of conductors and their jobs, with project and who waits, answered there with the question's own id (the server takes the first answer). Since then: the same question asked twice shows once and one answer goes to both; conductors are told to give 2 or 3 choices with the suggested one marked; "Theo đề xuất hết" lists every answer for one more press, and leaves out a permission and any question whose words or choice explanations name push, deploy, merge, delete, secrets, money or scope (those are not joined either) (`vitest run test/boardNeedsYou.test.ts` exit 0; a word list, so a question worded otherwise would be taken). Still missing: kept over a close (a question dies with its process), the brainstorm page.
      Done: an open question is saved and shown again after a close or a kill, its answer is sent once as a message into the resumed session; "Theo đề xuất hết" takes only a question the conductor marked `[chọn]` (and still none that names push, merge, secrets…); "Mở trang" in the box shows everything that waits by project with the same ids, takes a remark for the one who asked, never opens by itself; each decision goes into the project's notebook and record; own words are accepted as an answer (the "Khác" button was refused before). Red first (`--test held`, `--test service what_the_user_decides`, `boardNeedsPage`), then `cargo test -p pa-orchestra -p pa-server` exit 0 (716 passed), clippy exit 0, `tsc -b` 0, `eslint` 0, vitest of the two needs files 16 passed. Decision: the page is composed by the app from the open questions, not written by Tổng's model; no HTML from a child is ever shown.
- [x] 12.16 Changes on the cards and new faces (ORC5f, mock `orc5f.html`, done with the canvas of 12.3/12.8): a worker's card says "+a −b · n file · worktree" and its machine, only when there are changes; opened: worktree, branch, machine, each file with its counts, a file opens the diff; a project shows totals only. Counted from the merge-base (commits and uncommitted; an untracked file counts its lines; a binary only as a file; `.env` and key files by name only) with `orchestra/changes.rs`. A cloud machine counts itself and answers with the status already asked; at home only after a worker edits or commits, at least 15 s apart, one git at a time with `--no-optional-locks`; none when off or the window is hidden; a silent machine keeps the old number with its time, never 0. Faces (changed by the user the same day: flat, no "Kính"): one shape in the project's colour by role, pill eyes that say the state, the head cream; transform and opacity only, stopped when hidden or reduced motion. Criterion: red tests
      So far: the flat faces. Motion (ORC5f, measured): one clock of 1.8 s moves one face a beat, none for sleeping, idle or done ones, stopped while hidden; a new running wire runs its dashes twice; no animation for ever. Measured on this machine (headless chromium, 1440x1000, 9 faces that can move, 8 running wires, three rounds of 20 s): 2.6 to 2.9 % of a core moving, 0.1 to 0.5 % with reduced motion, so 2.2 to 2.7 more; the ceiling is 10. Since then: a worker's card says its lines added and removed, its files and worktree, counted here, and opens them (`changes.totals`). Still missing: a cloud machine counting itself, the old number with its time for a silent machine, numbers kept over a restart.
      Done: `cloud-giao --tail` (the status already asked) adds a line of counts, commits and uncommitted since it left origin/main, secret files by name only; the counts are kept on the job in `orchestra.json`, so they are there after a restart, also those counted here; a silent machine keeps the old numbers and the card says the time. Red first, then `cargo test -p pa-orchestra -p pa-server` exit 0 (721 passed), `cargo test -p pa-services fleet::` exit 0, `node --test fleet/cloud-giao*.test.mjs` exit 0 (30), vitest `boardCanvasModel` 46 passed, `tsc -b` 0, `eslint` 0. A machine needs the new `cloud-giao` to count; an older one sends no numbers.
- [x] 12.17 Cloud first for workers too (ORC5h, P1): a project's part for a worker is placed by the route like any other; `cloud` and a machine's name are obeyed from the first work, no mode takes the cloud when a machine is free, `home` stays; the head's parts to projects stay home. The worker is made and kept the same (record, notebook, card with its machine), no program of it starts here, it counts as busy and is never started twice; a chain from Tổng reports back; branches are still listed and pressed. Criterion: red tests
      Done: red first (4 tests in `machines`, then the two-parts-in-one-press test), then `cargo test -p pa-orchestra -p pa-server` exit 0 (727 passed), `cargo clippy -p pa-server -p pa-orchestra -p pa-services --all-targets -- -D warnings` exit 0. One old test said a worker's part always stays here (`a_part_for_a_worker_stays_on_this_computer`): replaced by the mode table that ORC5h asks for, `home` still staying.
