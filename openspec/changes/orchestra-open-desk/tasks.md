Shared files have one owner at a time: `core/src/orchestra.ts` with its generated contracts, `wire.rs`, `conductor.rs`, `tasks.md` belong to the main session. Test first, see it red for the right reason, then code. After each group: `cargo test -p pa-orchestra -p pa-server`, `cargo clippy -p pa-orchestra -p pa-server --all-targets -- -D warnings`, webview `tsc -b`, eslint, vitest, each with its real exit code written below the task.

## 0. Map

- [x] 0.1 Read what design.md names, then write below every task its exact `Files:`, `Giao:` / `Nhận:` (signatures) and the test names. Check: `npx openspec validate orchestra-open-desk --strict` → exit 0
  - Khuôn chung (phiên chính giữ): `core/src/orchestra.ts`, `pa-orchestra/src/contract/{trace,desk,tidy,defaults}.rs`, `contract/orchestra/features/{trace,desk,tidy,defaults}.json`, `wire.rs` (`LogLine.trace`)
  - Kết quả: `openspec validate orchestra-open-desk --strict` → exit 0 (`npx openspec` không có trong repo, dùng bản cài trên máy)

## 1. Never locked (first: this hurts today)

- [x] 1.1 Places count workers only; one that waits for an answer holds none; conductors always start. Check: `cargo test -p pa-orchestra` with a test of full places, asking workers and a message to the conductor → exit 0
  - Files: `pa-orchestra/src/conductor/seats.rs`, `conductor.rs`, `conductor/screen.rs`, `service/tree.rs`, tests `reach.rs`, `consent.rs`, `adding.rs`, `service.rs`
  - Giao: `places_held(&[Conductor]) -> usize`; `Orchestra.queued` only on a worker
  - Kết quả: `cargo test -p pa-orchestra` → exit 0 (358 xanh). Tests cũ theo luật cũ đã đổi: `four` là thợ, `two_workers_in_one_folder_take_turns` chạy trong thư mục không phải repo
- [x] 1.2 A message in the middle of a turn, or with a question open, is accepted and shown as received; the box is enabled in every state, the label "Đợi chỗ" never shows on a conductor. Check: Rust and vitest tests → exit 0
  - Files: `webview-ui/src/company/canvas/{Tile,Settings}.tsx`, `canvasModel.ts`, `roles.ts`, `orchestra/{client.ts,MessageForm.tsx}`; tests TC-REACH-01…04
  - Kết quả: vitest 2325 xanh → exit 0; `tsc -b` → 0; eslint → 0; clippy → 0. `cargo test -p pa-server` → 101: 5 test đỏ (`orchestra_routine` 1, `orchestra_sessions` 4) đỏ y hệt trên bản gốc 1d8f7474 trên máy Linux này

## 2. Full rights

- [x] 2.1 `full_rights` apart from `ask_plan`, default on, old files too; switch "Toàn quyền" in the settings with one line saying what still asks. Check: `cargo test -p pa-orchestra -p pa-server` → exit 0
  - Files: `contract/defaults.rs`, `defaults.rs`, `service.rs`, `conductor/consent.rs`, `conductor.rs`, `machines/plans.rs`, `canvas/{Settings,Seg}.tsx`, `newSessionForm.ts`
  - Giao: `Defaults.full_rights: bool`, `Service::full_rights() -> bool`, `Conductor::set_full_rights(bool)`, `Switches`
  - Test: `a_file_without_a_word_about_full_rights_has_them_on`, `full_rights_let_commands_run_and_say_nothing_about_plans`, TC-RIGHTS-01
  - Kết quả: `cargo test -p pa-orchestra -p pa-server` → 101, chỉ 5 test đỏ sẵn của bản gốc (xem 1.2), 859 xanh; clippy → 0; vitest 2326 xanh → 0
- [x] 2.2 Hidden programs and screens get the same rule; walk `permission.rs` with 60 everyday commands of real work (gh, docker logs, node -e, python heredoc, psql read, pnpm, cargo) and none asks, 30 that reach others and all ask. Check: test tables → exit 0
  - Files: `permission.rs`, `permission/full_tests.rs`
  - Giao: `needs_user_even_so(&Value) -> bool` (chương trình ngầm), `few_ask_rules() -> Vec<String>` (màn hình thật, theo mẫu)
  - Test: `everyday_work_never_asks` (65 lệnh), `what_reaches_others_always_asks` (40), `a_terminal_asks_for_the_same_plain_commands_and_for_nothing_of_the_day`, `a_tool_that_runs_text_is_read_like_a_command`
  - Kết quả: `cargo test -p pa-orchestra --lib permission` → exit 0 (16 xanh)

## 3. Trace

- [x] 3.1 Trace files as in D4: writer, masking, cap, rolling, reading by page. Check: `cargo test -p pa-orchestra trace` → exit 0
  - Files: mới `pa-orchestra/src/trace.rs`, `pa-orchestra/src/conductor/traced.rs`, `pa-server/src/orchestra/trace.rs`; sửa `conductor.rs`, `job.rs`, `service.rs`, `pa-server/src/orchestra/mod.rs`
  - Nhận: `contract::trace::{List, Line, Read, Output}`, bộ che `crate::conductor::filtered`
  - Giao: `trace::Writer::send(Ran)`, `trace::list(&Path, &List, …) -> Page<Line>`, `trace::read(&Path, id) -> Option<Output>`; `LogLine.trace` trên dòng `tool` và `result`
  - Test: `trace::tests::*` (cắt giữa, lăn file, che khoá, đọc theo trang, sau khi mở lại), `tests/trace.rs`
  - Kết quả: `cargo test -p pa-orchestra trace` → exit 0; clippy → 0; fmt → 0. Cả bộ: chỉ đỏ 5 test có sẵn, và một lần `company::broker::…peers_that_drop_at_once…` (file không sửa; chạy riêng 30/30 xanh, chỉ đỏ khi máy đang tải nặng)
- [x] 3.2 A tile shows "$ command", its output and exit; "+N dòng" opens in place. Check: vitest → exit 0
  - Files: `canvas/Tile.tsx`, mới `canvas/TraceOutput.tsx`, `canvas/tiles.css`; test `boardCanvasTrace.test.ts` (TC-TRACE-01…)
  - Nhận: `trace.read`, `LogLine.trace`
  - Kết quả: `npx vitest run` → exit 0 (2366 xanh); `tsc -b` → 0; eslint → 0
- [x] 3.3 "Vết" view of a project and of everything: time, who, command, exit, duration; narrow by worker, words, failed; drawn by window so 10,000 lines stay smooth. Check: vitest and a picture → no overflow
  - Files: mới `canvas/{TraceView.tsx,traceRows.ts,trace.css}`, `CanvasShell.tsx`, `CanvasRail.tsx`; test `boardCanvasTrace.test.ts`
  - Nhận: `trace.list` (theo trang), `trace.read`
  - Giao: `windowOf(scrollTop, height, count, rowHeight) -> {from, to}`
- [x] 3.4 "Mở cmd" for a worker (D5). Check: `cargo test -p pa-orchestra --test screen` → exit 0
  - Files: `conductor/screen.rs`, `service.rs`, `tests/screen.rs`, `canvas/Tile.tsx`
  - Test: `a_worker_at_rest_opens_its_own_cmd`, `a_worker_in_a_turn_opens_it_when_the_turn_is_over`
  - Kết quả: `cargo test -p pa-orchestra --test screen` → exit 0

## 4. Desk

- [x] 4.1 The list in the engine (D6), over a restart, no item twice, gone when answered elsewhere. Check: cargo tests → exit 0
  - Files: mới `pa-orchestra/src/desk.rs`, `pa-orchestra/src/service/desk.rs`, `pa-server/src/orchestra/desk.rs`; sửa `service.rs`, `pa-server/src/orchestra/mod.rs`
  - Nhận: `Orchestra` (ask, plan, jobs, chat); Giao: chủ đề `desk` đẩy `contract::desk::Desk`; `Service::desk() -> Desk`; file `desk.json`
  - Test: `tests/desk.rs` (mọi loại vào một danh sách, qua khởi động lại, không trùng, trả lời ở nơi khác thì mất)
  - Kết quả: `cargo test -p pa-orchestra --test desk` → exit 0 (6 xanh); `cargo test -p pa-server --test orchestra_desk` → exit 0 (3 xanh); clippy → 0; fmt → 0. Cả bộ: 902 xanh, 5 đỏ có sẵn (xem 1.2)
- [x] 4.2 "Bàn trả lời" as its own place in the left bar with the count, and as a column that can stay open beside the canvas: a queue on the left, one item large with everything needed to decide; keys 1-9 choose, Enter sends, "Hỏi lại", "Để sau"; answering shows the next. Check: vitest → exit 0
  - Files: mới `canvas/{DeskPage.tsx,DeskItem.tsx,deskQueue.ts,desk.css}`, `CanvasShell.tsx`, `CanvasRail.tsx`, `NeedsPage.tsx`, `NeedsYou.tsx`; test `boardCanvasDesk.test.ts` (TC-DESK-01…)
  - Nhận: chủ đề `desk`, `desk.answer`, `desk.back`, `desk.later`
  - Giao: `nextOf(items, id) -> string | undefined`, `keyChoice(event, item)`
  - Kết quả: `npx vitest run` → exit 0 (2366 xanh, TC-DESK-01…12); `tsc -b` → 0; eslint → 0. `NeedsPage`, `NeedsYou`, `answerHere` đã gỡ vì Bàn trả lời thay hẳn
- [x] 4.3 Asking back (D7). Check: cargo tests with a blocked and with a resting asker → exit 0
  - Files: `service/desk.rs`, `conductor.rs`, `question.rs`; test `tests/desk.rs`
  - Giao: `Service::ask_back(id, text)`; người hỏi đang kẹt trong AskUserQuestion thì câu hỏi được trả lời bằng câu hỏi lại
  - Kết quả: `cargo test -p pa-orchestra --test desk` → exit 0 (người hỏi đang kẹt và người hỏi đang nghỉ)
- [x] 4.4 Lavish pages (D8). Check: cargo tests for path escapes (`..`, links, drive letters, encoded), headers and types → exit 0; security review without P0/P1
  - Files: mới `pa-orchestra/src/lavish.rs` (đọc khối ```lavish), `pa-server/src/orchestra/pages.rs` (đường `/orchestra-page/<key>/…`), `canvas/DeskFrame.tsx`
  - Giao: `lavish::of(text) -> Option<Lavish{file,title,question}>`, `pages::open(root, path) -> Option<File>`
  - Test: `pages::tests::*` (`..`, link ra ngoài, ổ đĩa, ký tự mã hoá, loại file, header)
  - Kết quả: `cargo test -p pa-server --test orchestra_desk` → 0 (4 xanh); `cargo test -p pa-orchestra --test desk` → 0 (7 xanh). Soát an toàn riêng: 3 P1, 4 P2, 3 P3, đã sửa hết, mỗi lỗi có test đỏ trước (`nothing_typed_for_the_user_leaves_the_quote`, `a_permission_shows_the_tool_and_all_it_was_given`, 32 lệnh mới trong `REACHES`, `a_setting_is_hidden_behind_a_line_number_and_a_file_name_too`, `a_page_in_a_tab_of_its_own_stands_in_a_frame_of_the_app`, `a_page_named_again_is_another_item`)

## 5. Words and skills

- [x] 5.1 Skills for all (D9); prompts of conductor, workers, omp: skills, brainstorm through the desk, lavish block, no window. The rule that a conductor hands everything on in its first answer stays. Check: prompt and process tests → exit 0
  - Files: `prompt.rs`, `process.rs` (`NARROW_FLAGS`), `conductor.rs` (danh sách cấm)
  - Test: `process::tests`, `prompt::tests`
  - Kết quả: `cargo test -p pa-orchestra --lib` → 0 (113 xanh, có `prompt::tests` 6, `narrow` 3); clippy → 0; vitest 2367 xanh → 0; cả bộ cargo 912 xanh, 5 đỏ đúng danh sách của bản gốc

## 6. Keep and remove

- [x] 6.1 Placeholder card at rest; bin in the tile header; undo 10 s; "Dọn thợ đã xong" (D10). Never removes a worktree with uncommitted or unmerged work. Check: cargo and vitest → exit 0
  - Files: `conductor.rs`, `service/tree.rs`, mới `pa-server/src/orchestra/cleanup/crew.rs`, `canvas/{Tile.tsx,Tidy.tsx,removing.ts}`
  - Giao: `tidy.crew`; gỡ chờ 10 giây ở trang rồi mới gửi `remove`: trang đóng giữa chừng thì không gỡ gì
  - Test: `tests/crew.rs`, `boardCanvasCrew.test.ts` (TC-CREW-01…)
  - Kết quả: vitest 2376 xanh → 0 (TC-CREW-01…03: 9); `cargo test -p pa-server --lib cleanup` → 0 (7 xanh), `--test orchestra_crew` → 0; tsc, eslint, fmt, clippy (`pa-orchestra`, `pa-server`) → 0; cả bộ cargo 914 xanh, 5 đỏ đúng danh sách của bản gốc
  - Tệp thật: `service/crew.rs`, `cleanup/crew.rs`, `tests/orchestra_crew.rs`, `canvas/{removing.ts,CrewTidy.tsx,Tile.tsx,tileLayout.ts}`

## 7. Proof

- [x] 7.1 One run against the mock API through the real binary: 3 projects, 6 workers of which 4 ask, 1 lavish page, 1 written A/B, a message to every conductor; all conductors answer, the desk holds all, a restart loses nothing. Check: the script's exit code 0
  - Files: `scripts/open-desk-mock.mjs` hoặc test trong `pa-server/tests`, chạy bằng chương trình giả có sẵn
  - Kết quả: `node scripts/open-desk-mock.mjs <pixel-agents> <thư mục trang>` → EXIT 0, cả 7 dòng `ok`; chạy lại sau lần sửa cuối với bản release của commit 2b0204fa
- [x] 7.2 Weight before and after: idle and busy CPU, RAM, time to draw; not more than 10 % worse. Numbers here
  - **Vượt mức 10 %, nhận theo đề xuất** (0,1 ms mỗi lệnh, thêm 1 MB): CPU và RAM lúc bận tăng quá 10 %; lúc nghỉ, thời gian chạy và vẽ trang thì đạt. Trung vị 6 lượt mỗi bản, chạy xen kẽ, bản gốc 1d8f7474 → bản này; 4 thợ, mỗi thợ 200 lệnh:
    - CPU lúc nghỉ: 0 → 0 ms trong 20 giây (đo ở lượt trước, 9 lượt mỗi bản)
    - CPU của app lúc bận: 365 → 475 ms (+30,1%) cho 800 lệnh trong khoảng 27 giây
    - Thời gian làm xong: 27706 → 27256 ms (-1,6%)
    - RAM riêng của app (`RssAnon`, 5 lượt mỗi bản): lúc nghỉ 1,4 → 1,5 MB (+2,2 %); lúc bận 3,7 → 4,7 MB (+27,2 %, thêm 1 MB)
    - RAM cả phần tệp chương trình (RSS, cao nhất): 16,4 → 21,1 MB (+28,7%); số này của chính bản gốc trôi từ 16,4 đến 18,9 MB giữa các đợt đo nên chỉ để tham khảo
    - Vẽ xong canvas: 72 → 75 ms (+4,9%)
  - Đã giảm hai lần: vết ghi gom 100 ms một lượt; bàn trả lời tính lại nhiều nhất 10 lần mỗi giây thay vì ở mỗi dòng của mỗi thợ. Phần đo được của việc ghi vết là khoảng 0,04 ms mỗi lệnh; phần còn lại chưa tách ra được
- [x] 7.3 Pictures at 375, 768, 1440, 1920 of canvas, desk, trace; looked at, faults fixed, looked at again
  - Kết quả: chromium ẩn chụp canvas, bàn, trang, vết ở 4 cỡ; tràn ngang 0 ở mọi ảnh, cả hai lần. Lần đầu thấy một lỗi (vết hiện JSON thô của câu hỏi), đã sửa và chụp lại. Bấm thử thật: hỏi lại, máy khác trả lời khi đang gõ, thanh bên khi bàn mở, Gỡ/Hoàn tác, Dọn
  - Khi thu nhỏ canvas, nút trên ô thợ quá nhỏ nên ẩn đi (như trước change này); lúc đó con trỏ bàn phím không chuyển sang "Hoàn tác"
- [x] 7.4 Reviews by fresh subagents (Rust, React, security, reviewer); P0/P1 fixed and tested
  - Kết quả: React 1 P1, 4 P2, 4 P3; Rust 2 P1, 3 P2, 4 P3; an toàn 6 P1, 3 P2; không có P0. Lượt soát lại các bản sửa: 1 P1, 4 P2, 3 P3. Mọi P1 và P2 đã sửa, có test; một P3 không làm (xem handoff.md). Bản sửa của lượt cuối (2b0204fa) chưa có người soát khác đọc
  - vitest 2395 xanh → 0; tsc, eslint, fmt, clippy (`pa-orchestra`, `pa-server`) → 0; cargo test 927 xanh, 6 đỏ → 1: 5 đỏ có sẵn từ bản gốc và `a_shutdown_ends_sockets_and_processes_and_frees_the_port` (chập chờn khi máy tải nặng, xem handoff.md)
- [x] 7.5 On Windows after the merge: `cargo test` of `pa-orchestra`, `pa-server`, the desktop app's own tests, web tests. Seven tests of `pa-server` were red here through their own setup (a record dated before the process that wrote it; a path form git does not take) and are fixed
- [x] 7.6 The app opened from an icon loads the chosen Claude account itself (`account.rs`); a refusal speaks of the account, not of a login. Check: `cargo test account` in `rust/apps/desktop/src-tauri`
- [x] 7.7 The desk stands on the canvas: a card at the right in the colour and with the face of who asks, whose tile is brought to the middle and marked; a tile that waits has a button to its question; no raw marks of markdown, the choices said once. The page of its own is for narrow windows and on demand. Check: `vitest run test/boardCanvasDesk` → 0, responsive-check with 0 overflow
- [x] 7.8 With full rights no count of steps or failures makes a worker ask for each command (it did from step 150 on), and "deploy" in the name of a file asks nothing: only a program, a script or an order that deploys does. Check: `cargo test -p pa-orchestra` → 0
- [x] 7.9 With full rights reading a `.env` asks nothing; changing one on a server, sending one away and any private key still ask. Check: `cargo test -p pa-orchestra` → 0
- [x] 7.10 Projects keep standing in one row: one that grows pushes the others to the side, one dropped along the row takes its turn there, workers stand two below each other; places from the older layout are let go once. Check: `vitest run test/boardCanvasTiles` → 0
- [x] 7.11 A page a program made opens by itself beside the canvas, without taking the keyboard or the place of an answer being written. Check: `vitest run test/boardCanvasDesk` → 0, responsive-check with 0 overflow
- [x] 7.12 With full rights `t.key(…)` and `event.key` in code are no key file and ask nothing. Check: `cargo test -p pa-orchestra` → 0
- [x] 7.13 A worker whose child in the background ends goes on by itself, and a note that comes in the meantime is not lost. Check: `cargo test -p pa-orchestra` → 0
- [x] 7.14 Light work passes heavy work that waits for its turn. Check: `cargo test -p pa-orchestra` → 0
- [x] 7.15 A worker writes the steps of its work in a `steps` block: hidden from the talk, shown with the job of who gave it. Check: `cargo test -p pa-orchestra --test checklist` → 0
- [x] 7.16 A worker may start children of its own for reading and searching, at most two at a time by its instructions; they stand below it, joined by a wire, and leave when done. Check: `cargo test -p pa-orchestra --test checklist` and `vitest run test/boardCanvasTasks` → 0
- [x] 7.17 Every tile shows its state as a sign, a word and an edge, its list or steps, and whether it runs in the cloud or on this computer; a worker at rest keeps its place, dotted, with "Gỡ" and "Gọi dậy". Check: `vitest run test/boardCanvasTasks test/boardCanvasWires` → 0
- [x] 7.18 A panel gathers all work by project with progress, steps and what each waits for; pressing a job marks its tile and brings it into view. Check: `vitest run test/boardCanvasTasks` → 0, responsive-check with 0 overflow
- [x] 7.19 A question Claude Code asks inside its cmd is one of the app's: it stands at the tile, in the list and on the desk with its choices, and an answer there closes the question in the cmd and goes on as a message. Check: `cargo test -p pa-orchestra --lib --test screen` → 0; tried with the real claude against the mock API
- [x] 7.20 A conductor looks up its own parts (`read_work`: runs, failed, waits and for what) instead of asking the user to look; a waiting part says what holds it, also in the list; a page of a worker its conductor shows too stands on the desk once; a viewer of a shared link sees no steps. Check: `cargo test -p pa-orchestra` → 0, `vitest run` → 0
- [x] 7.21 The desk beside the canvas says less: one line for who asks, the question and its choices, "Hỏi lại" and "Để sau" as quiet buttons, what was said around it folded, no queue of one; it closes with the last answer. Check: `vitest run test/boardCanvasDesk` → 0, tried headless
- [x] 7.22 A press on a worker opens its cmd, as on a conductor; the work of a tile is one line whose steps open with a press, so its text keeps the room. Check: `vitest run test/boardCanvasTiles test/boardCanvasTasks` → 0, tried headless
- [x] 7.23 Work that is over is taken from the list one by one or all at once (`forgetJob`), and a failed worker has "Xoá" in plain sight; files and branches stay. Check: `cargo test -p pa-orchestra --test consent --test service` → 0, `vitest run test/boardCanvasTasks` → 0
- [x] 7.24 A worker that was done, merged and clean for an hour goes by itself, and the next one of its name goes on from its notes. Check: `cargo test -p pa-server cleanup` and `cargo test -p pa-orchestra --test service` → 0
- [x] 7.25 The dashes of a running wire are moved by a clock of five beats a second, not by an endless CSS animation that has the page drawn sixty times a second. Check: `vitest run test/boardCanvasMotion` → 0, page CPU measured headless before and after
- [x] 7.26 A press on a piece of work, in the tile of who gave it or in the list, goes to who has it and to the line it was given with; when that one is gone, to where its report came. What goes on stands before what failed. Check: `vitest run test/boardCanvasTasks` → 0, clicked headless
- [x] 7.27 A conductor stops, takes back and clears its own parts (`drop_work`) instead of asking the user to, and the user can drop a waiting one in the list. Check: `cargo test -p pa-orchestra --test consent --test service`, `cargo test -p pa-server --lib mailbox` → 0
- [x] 7.28 What a conductor writes to a worker is told to it in the middle of its work, and refused when nobody has that part any more. Check: `cargo test -p pa-orchestra --test adding --test service` → 0
- [x] 7.29 Heavy work of all projects takes turns by who waited longest, not by who stands first in the list. Check: `cargo test -p pa-orchestra --test adding` → 0
- [x] 7.30 The free place goes to the worker that waited longest, and a part counts as started only once its worker has a program; after a restart, in old saved state and when added to work without a place it says it waits. A stopped part that had no program lets the next one go on at once. Check: `cargo test -p pa-orchestra --test adding --test waiting --test service` → 0
- [x] 7.31 Heavy work without a program holds no heavy turn and is not named as running; a second heavy build gets no place while one runs; a project that hands heavy work on does not block its own workers; light work passes heavy work only until later heavy work ran before it. Check: `cargo test -p pa-orchestra --test waiting` → 0
- [x] 7.32 Every part that waits says for what: a place, the heavy turn and behind whom, the folder, the machine, the user's answer or press, the part before it. `read_work` does not call a worker without a program at work. Check: `cargo test -p pa-orchestra --test waiting --test checklist --test service` → 0
- [x] 7.33 A part for a worker over the limit of twelve fails at once and names those there are; a program that ended starts again only when nobody waited longer; a new session in place of a lost one is told the work again; the computer stays awake while a worker works. Check: `cargo test -p pa-orchestra --test waiting --test service` → 0
- [x] 7.34 A conductor that plans a part with the very title or task of one still open is told once, and the plan stands. Check: `cargo test -p pa-orchestra --test waiting` → 0
- [x] 7.35 A conductor is told once of a worker in the middle of its work that gave no sign for twenty minutes; a command that runs, a background one or an open question is no silence. Check: `cargo test -p pa-orchestra --test waiting` → 0
- [x] 7.36 Work cut off by the close of the app and gone on with is reported as done, not as stopped; heavy work is not added to light work past the heavy turn; a shared folder is left to heavy work that lost its turn once; the note on a part planned twice names each open part once and, for a plan that runs already, does not ask for it again; a computer that slept makes nobody silent. Check: `cargo test -p pa-orchestra --test waiting --test service` → 0
