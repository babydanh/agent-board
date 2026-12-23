# Tasks

- [x] 1.1 One hook and shared parts for both frames. Criterion: BoardShell unchanged for the user, full vitest exit 0.
- [x] 1.2 Canvas model and layout. Criterion: tests on 60 sessions in 12 projects, no overlap.
- [x] 1.3 Shell: canvas, kanban, rail, message box, side panel, menus. Criterion: screenshots at 1440 and 768.
- [x] 1.4 Conductors on the canvas and their panel. Criterion: screenshots, no style of Orchestra outside its scope.
- [x] 2.1 Inventory of every function with place and state. Criterion: `openspec validate board-canvas --strict`.
- [x] 3.1 The app finds or starts the Board and relays its routes. Criterion: `cargo test -p pa-server --test orchestra_board`, `cargo test -p pa-cli --test orchestra_board`.
- [ ] 3.2 The built app on a temporary home with two projects: every rail entry and a session panel, no page error.
- [ ] 4.1 Keyboard, screen reader names, reduced motion, 375 to 1440 wide without overflow.
- [ ] 5.1 Reviews by react-reviewer and security-reviewer; P0 to P2 fixed.
- [ ] 6.1 (later phases) Restyle what `inventory.md` marks "Thành phần cũ trong khung mới".
