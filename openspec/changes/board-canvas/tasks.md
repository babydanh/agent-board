# Tasks

- [x] 1.1 One hook and shared parts for both frames. Criterion: BoardShell unchanged for the user, full vitest exit 0.
- [x] 1.2 Canvas model and layout. Criterion: tests on 60 sessions in 12 projects, no overlap.
- [x] 1.3 Shell: canvas, kanban, rail, message box, side panel, menus. Criterion: screenshots at 1440 and 768.
- [x] 1.4 Conductors on the canvas and their panel. Criterion: screenshots, no style of Orchestra outside its scope.
- [x] 2.1 Inventory of every function with place and state. Criterion: `openspec validate board-canvas --strict`.
- [x] 3.1 The app finds or starts the Board and relays its routes. Criterion: `cargo test -p pa-server --test orchestra_board`, `cargo test -p pa-cli --test orchestra_board`.
- [x] 3.2 The app's server with the built page on a temporary home with two projects: every rail entry and a session panel, no page error, no console error. Criterion: `tools/e2e-board.mjs` on `cargo test -p pa-cli --test canvas_e2e --no-run`, exit 0. Headless Edge: the desktop window itself is not covered.
- [x] 4.1 Keyboard, spoken names, reduced motion, 375 to 1440 wide without overflow, no text under 12px. Criterion: `tools/sweep.mjs` on the made-up Board, 0 findings. A screen reader itself was not used.
- [x] 5.1 Reviews by react-reviewer and security-reviewer; P0 to P2 fixed. (security: no finding; react: one P1, three P2, two P3, all fixed. The hidden question is covered by a test, the dialog focus by a headless run; the two composer lines have no test, the repo renders no component in tests.)
- [x] 6.1 Every function that `inventory.md` listed as old is redrawn.
