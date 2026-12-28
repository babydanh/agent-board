## 1. Light (fork, on danh1)

- [x] 1.1 Cap redraws of unfocused terminals at 10 a second. Criterion: `cargo test -p templum` → exit 0, new test red first
- [x] 1.2 Hide and show a block, and a group of blocks; saved. Criterion: `cargo test -p templum` → exit 0
- [x] 1.3 Rest while minimised. Criterion: `cargo test -p templum` → exit 0

## 2. Look (fork)

- [x] 2.1 Faces: nine flat shapes, one eye colour, eyes tell the state. Criterion: picture compared with the mock-up
- [x] 2.2 Project frames and Tổng, wires between them. Criterion: picture compared with the mock-up

## 3. Gate on the user's PC

- [ ] 3.1 Windows build; idle under 5% of a core, dragging under 25%, 20 terminals under 300 MB, p95 under 16.7 ms
- [ ] 3.2 Vietnamese typing with the user's input method

## 4. Engine

- [x] 4.1 Hand over work, plan, "Cần bạn", stop and continue, +/- from the engine. Criterion: one real job, Tổng to three workers
- [x] 4.2 Cloud workers as live blocks. Criterion: a job goes to the cloud, comes home and is cleaned

- [x] 4.3 The conductor says the goal, the reason and the limits back in at most three lines above the plan; the user corrects it before run. Criterion: engine test, then one real job
- [x] 4.4 A part ends with proof the user can open (check output, link, file or picture), kept per attempt. Criterion: a part without proof is not shown as done
- [x] 4.5 "Sửa nếp": a correction becomes a saved rule or skill in the project's repository, shown to the user first. Criterion: the next new session follows it
- [x] 4.6 Routines: woken by an event first, by a timer at most once an hour, always in a fresh session, a script first and the model only when the script finds something. Criterion: a day without events costs no model call
- [x] 4.7 A routine must have run once by hand with a clean result before it may run alone. Criterion: engine test
- [x] 4.8 The window shows what 4.5 to 4.7 need: a habit to keep, change or drop, and the routines with run, run alone and remove. Criterion: pictures against a real engine
- [x] 4.9 Workers of one repository run side by side: each in a worktree the app makes, one that is alone in the folder. Found by the trial of 4.1, where three workers waited for one another. Criterion: three workers at work at once on one real job

## 5. Replace

- [ ] 5.1 Move the remaining pages, compare feature by feature, keep the old installer

## 6. The look in the Orchestra window

- [x] 6.1 Conductors and children as terminal tiles, one frame for each project, wires from Tổng; dragged, stretched and folded, and kept so. Criterion: `vitest run test/boardCanvasTiles.test.ts` → exit 0, new tests red first
- [x] 6.2 Colours, thin top bar with the zoom, bar of tools at the foot. Criterion: `responsive-check.ts` → exit 0, pictures compared with Templum's
- [x] 6.3 Installed and looked at with the user's own projects

## 7. Shells on the canvas

- [x] 7.1 A real shell in the tile of a conductor, with a switch to the talk. Criterion: a command typed in the tile answers, in headless Chrome against a real engine
- [x] 7.2 Tiles dragged by any part, frames by their ground, and a tile moved before stays. Criterion: the same run, measured before and after
- [x] 7.3 A shell in the worktree of a job, and on the cloud machine of a cloud job. Criterion: `cargo test -p pa-server --test orchestra_terminal` → exit 0, and a command typed in the tile of a job answers from its worktree in headless Chrome
- [x] 7.4 The tile of a conductor opens with the talk, its shell one press away; the panel beside the canvas opens with what goes on below the conductor. Found by the user, who gave work to a program in the shell. Criterion: `vitest run test/boardCanvasTiles.test.ts test/boardConductorWatch.test.ts` → exit 0, new tests red first
- [x] 7.5 The tile of a conductor is one terminal that is the conductor: no shell to choose, which the user took for the conductor twice. Criterion: `vitest run test/boardCanvasTiles.test.ts` → exit 0, red first, and words typed on the black ground stand in the talk in headless Chrome
- [x] 7.6 The tile of a conductor shows its own tool calls and what came back, as Claude Code does. Criterion: `cargo test -p pa-orchestra --test steps` and `vitest run test/boardCanvasTiles.test.ts` → exit 0, red first

## 8. Claude Code itself on the canvas

- [x] 8.1 An idle window costs next to nothing: the ledger sends only sessions that matter, and an unchanged tree draws nothing. Criterion: `vitest run test/projectStore.test.ts` → exit 0, red first, and the engine measured at rest
- [x] 8.2 The head's own Claude Code in its tile while the user works there. Criterion: `cargo test -p pa-orchestra --test screen --lib` and `vitest run test/boardCanvasTiles.test.ts test/orchestra/terminal.test.ts` → exit 0, and one real job split from the terminal, its report summed up there
- [x] 8.3 The same for the projects below the head; a question asked there shows on the drawn tile. Criterion: the same tests, and a real `git push` that stops to ask
- [ ] 8.4 Installed, and looked at by the user with their own projects
- [x] 8.5 News of sessions builds the project tree once in a poll. Criterion: `cargo test -p pa-server --lib surface::` → exit 0, red first
- [x] 8.6 Terminals open outside move into the canvas with their talk. Criterion: `cargo test -p pa-orchestra --test service`, `cargo test -p pa-server --lib orchestra::sessions` and `vitest run test/boardCanvasMoveIn.test.ts` → exit 0, red first, and a real Claude Code moved that still knows what it was told
- [x] 8.7 A wire goes straight into the side of a frame with a free way, and the name of a group stands on its head. Criterion: `vitest run test/boardCanvasTiles.test.ts` → exit 0, red first
- [x] 8.8 A tile fills the window and goes back; a project of one tile has no frame around it. Criterion: `vitest run test/boardCanvasTiles.test.ts` → exit 0, red first
- [x] 8.9 A tile grows and shrinks from every side and corner; the head is told which projects there are. Criterion: `vitest run test/boardCanvasTiles.test.ts`, `cargo test -p pa-orchestra --test service` → exit 0, red first
- [x] 8.10 The head finds a project by its folder's name too, hears at once of a part for no project, and reads `projects.md` for how each one is; a terminal whose session was moved in is put right. Criterion: `cargo test -p pa-orchestra --test service`, `cargo test -p pa-os --test terminal` → exit 0, red first
- [x] 8.11 With the question off a plan starts by itself, on this computer when no machine takes it, and a terminal asks only for what reaches others (main, a merge, a deploy, secrets); what throws work away is refused. Criterion: `cargo test -p pa-orchestra`, `cargo test -p pa-server --lib orchestra::machines` → exit 0, red first, and `--test guard -- --ignored` with the real Claude Code against the mock API
- [x] 8.12 The tile of a child has one view: what it prints, kept after it ended, or where it stands and why. Criterion: `vitest run test/boardCanvasTiles.test.ts` → exit 0, red first
- [x] 8.13 What eight audits found: whole reports, work that goes on after the app was closed, news a program died with, a place held by a left command, remote parts that hung or failed for a slow network, a last good copy of the saved file. Criterion: the tests of 8.11 → exit 0
- [x] 8.19 Ô rộng hơn, và chữ trong log tô màu theo loại (lệnh, chữ nhấn, link, mã thoát, tiêu đề, lựa chọn A/B, câu bạn nhắn). Tiêu chí: `vitest run test/boardCanvasRich.test.ts` → exit 0
- [x] 8.20 A conductor hands every piece of work on in its first answer, finding out included, so it stays free for questions; the CLI's own Agent tool is denied to it. Check: `cargo test -p pa-orchestra` → exit 0
- [x] 8.21 Reading what is merely named "deploy" no longer asks the user; the buttons of a question stay in sight in its tile. Check: `cargo test -p pa-orchestra --lib permission::` → exit 0
- [x] 8.18 Mỗi ô ghi nó là gì và việc gần nhất được giao; phiên đưa vào mang nhãn "Cmd riêng", cả trong Theo dõi. Tiêu chí: `vitest run test/boardCanvasRoles.test.ts` → exit 0
- [x] 8.17 Mọi orchestra dự án một hàng ngang, thợ đi dọc xuống, ô kéo tới đâu nằm yên ở đó (thay 8.14 và 8.16 về cách xếp). Tiêu chí: `vitest run test/boardCanvasTiles.test.ts` → exit 0
- [x] 8.16 Tự chọn số cột để nhìn được to nhất, phiên riêng đứng cạnh orchestra, chữ to hơn. Tiêu chí: `vitest run test/boardCanvasTiles.test.ts` → exit 0
- [x] 8.15 Canvas đọc từ trên xuống (Tổng, orchestra dự án, thợ) và mỗi ô có nhãn vai. Tiêu chí: `vitest run test/boardCanvasTiles.test.ts` → exit 0
- [x] 8.14 Canvas tự xếp: cột và hàng thẳng, kéo thả là đổi chỗ, các phiên cùng thư mục chung một khung và con điều phối có nhãn. Tiêu chí: `vitest run test/boardCanvasTiles.test.ts test/boardCanvasModel.test.ts` → exit 0
