# HANDOFF: Orchestra, lane 2 của orchestra-factory-view (29/12/2026, danh4)

Phiên: cc-df8bafe2-db2b-426c-9827-3a49cc4677f6. Nhánh `cloud/danh4-nen`, chưa push.

## Mục tiêu

TC-CLOUD-02: phần gửi lên máy mang theo commit nền chỉ có ở máy nhà. TC-CLOUD-03: phiên trên máy đã dừng lượt mà chưa báo xong thì hiện là đang chờ trả lời.

## Trạng thái

- Code xong ở `262ee491`: `machines/bases.rs` (nền), `machines/rest.rs` (đã dừng lượt chưa), `plans.rs`, `parts.rs`. fmt, clippy bốn gói và test ba gói đều mã 0.
- Mục 6 "Salesbot rời cloud" của phần dưới đã có cách xử lý trong code, chưa thử trên máy cloud thật.

## Đã thử

- Đổi câu hỏi thành "Chưa rõ" khi máy im lặng lâu, để hiện lại nút chuyển máy → câu hỏi biến mất → bỏ; nay giữ câu hỏi và thêm " · máy đang im lặng".
- Đếm mọi commit của thợ đứng trước là "đủ nền" → che mất nền được nêu tên mà không có → nay nền nêu tên phải tra được hết.

## Ràng buộc

Không đổi (đã so).

## Câu hỏi còn mở, việc còn lại

- **Cho lane 1, trước khi phát hành:** `webview-ui/src/company/canvas/machines.ts` `lost()` chỉ nhận `run` + "Chưa rõ". Cần nhận cả `ask` có lý do kết thúc bằng "máy đang im lặng", nếu không sẽ không có nút chuyển máy cho phần đó.
- Cho lane 3: `waiting.rs` chỉ báo câu hỏi trong `job.ask`; phần dừng lượt nằm ở trạng thái `ask` và `reason`.
- Các giới hạn khác: `/data/home/nen-xong.md` trên danh4.

---

# HANDOFF: Orchestra, thợ rảnh và mã của thợ trên cloud (29/12/2026 đêm)

Phiên: cc-c1f6598f-b65f-43d3-81fb-0fbfacf3efa6 (tra OpenViking khi cần chi tiết).

## Mục tiêu

Người dùng: app phải tự phân bổ, "chịu khó phân phối lên cloud", xong thì dọn cloud; hết việc trùng, đỡ token, gọn, mượt.

## Trạng thái

- Bản 14bfa67ee đã cài lúc 21:35 và đang chạy. Chi tiết ở mục "Đợt tối ưu" bên dưới.
- Commit WIP ngay sau đó, CHƯA có kết quả test, CHƯA đóng gói:
  - `service/tree.rs`: `MAX_WORKERS` 12 chỉ đếm thợ đang có việc, `MAX_CREW` 40 tính cả thợ rảnh (TC-WAIT-26). TC-WAIT-15 và 24 đổi theo: 12 thợ phải thật sự có việc.
  - `machines/cloud.rs` `ahead_in`, `machines/plans.rs` `own_work`: việc gửi lên cloud lấy commit ở nhánh riêng của thợ (TC-CLOUD-01).
- danh4 đang chạy đỏ rồi xanh: `/var/tmp/az-engine/w.out` (mục "== DO", "== SUA", dòng cuối "xong").
- Cloud: `~/.pixel-agents/route.json` bật danh1, 3, 4 (2 việc) và danh5 (1 việc); Salesbot bỏ chế độ "chỉ máy nhà". Mỗi máy tối đa 3 phiên tmux, phiên xong mà không đóng vẫn chiếm chỗ.
- Gấu Trúc (LamThem j542, danh1): đã chuyển nhánh `tho-app/o27` sang bằng bundle và nhắn làm tiếp lúc khoảng 22:25; chưa xem kết quả.

## Tiếp theo

1. Đọc `w.out`: phần DO phải đỏ đúng lý do, phần SUA phải xanh.
2. Trọn bộ trên danh4: fmt, test `pa-orchestra pa-server pa-services`, clippy 4 gói `-D warnings` (mẫu `/var/tmp/az-engine/r3-run.sh`). Ổ đầy thì `cargo clean -p` bốn gói.
3. Đóng gói, báo người dùng trước khi đóng app, chờ lúc không có lượt test dài, rồi cài: `C:/Users/GIGABYTE/AppData/Local/Temp/claude/s/446364103069/scratchpad/cai2.ps1` (đổi tên bản sao lưu trước), mở bằng `V:/orchestra/Mo Orchestra.vbs`.
4. Kiểm Gấu Trúc, và việc Salesbot trên danh3, danh4 (j545 tới j549, j560).

5. **Nhắc khi việc xong (người dùng vừa than, 22:21): "sao task nào xong rồi tới đâu rồi nó không nhắc mình".** Nguyên nhân:
   - `webview-ui/src/company/canvas/news.ts` `useNews` chỉ báo khi `visibilityState` khác `visible`; cửa sổ app nằm sau cửa sổ khác vẫn tính là `visible`, nên gần như không bao giờ báo. Nút "Báo khi xong hoặc hỏng" cũng phải bật tay.
   - `rust/apps/desktop/src-tauri/src/waiting.rs` chỉ báo câu hỏi, không báo việc xong hay hỏng; `server.rs` `tell` bỏ qua khi app ở trước mặt, và chỉ báo một lần.
   - Dự định: `waiting.rs` báo cả phần xong, phần hỏng và dự án xong hết bằng thông báo Windows, kể cả khi app ở trước mặt; câu hỏi để quá 2 phút thì nhắc lại một lần. Bỏ `useNews` trong app để không báo hai lần. Test đỏ trước, trong `waiting.rs`.
6. **Salesbot rời cloud lúc 22:18** vì commit nền `e0b0ae86` chỉ có trên nhánh của thợ o19, còn thợ nhận việc là thợ khác (o37, o38). `own_work` mới gửi nhánh của chính thợ đó, chưa đủ cho ca này: cần gửi cả nhánh của phần đứng trước hoặc nhánh nền mà kế hoạch nêu.
   Gấu Trúc (j542) đã xong 22:20.

## Đã thử

- `instabox exec --timeout` quá 600 giây bị từ chối: chạy nền bằng `nohup setsid` rồi hỏi lại.
- Clippy trên Windows không thấy lỗi ở nhánh `cfg(not(windows))`: phải chạy cả trên cloud.
- Em lỡ `pkill cargo` trên danh4 khi máy có phiên khác: đừng lặp lại, chỉ tắt đúng tiến trình của mình.

## Ràng buộc

- Không push, không deploy, không đọc prod khi chưa hỏi trong lượt đó; Salesbot chỉ hỏi MỘT lần khi test xanh và soát xong.
- Không đóng phiên cloud còn mã chưa gộp khi người dùng chưa đồng ý. Không bật cửa sổ lên màn hình khi chạy thử.
- Trả lời 100% tiếng Việt, kết luận trước.

## Câu hỏi còn mở

- Đóng năm phiên cloud cũ (giữ mã): `bot-log-train`, `lich-timeline` (danh1), `admin-az`, `chup-lien-mach` (danh5), `handoff-20261228-134459` (danh3)? Đề xuất đóng cả năm.
- Người dùng cần trả lời câu xin phép gộp PR #65 ở ô "Demo novaplan"; nó chặn ba việc của LamThem.
- Defender bỏ qua thư mục build? Push nhánh `feat/orchestra`?
- Salesbot: 32 ca đỏ ngoài API được Backend báo là có từ trước, 3 suite API đỏ chưa xem.
- Thẻ "Quét lại chi nhánh ABBank" ghi hỏng nhưng thợ khác báo đã nạp ABBank: đừng chạy lại khi chưa kiểm.

---

# HANDOFF: Orchestra, ghép hai phần làm trên cloud (29/12/2026)

Ghép `cloud/danh4-az-engine` (phần máy) và `cloud/danh3-az-page` (giao diện) vào `feat/orchestra`. Dưới đây là hai bàn giao gốc, giữ nguyên.

## Sau khi ghép (29/12, phiên cc-c1f6598f), chỉ commit tại máy, chưa push

Hai lượt soát (phần máy, giao diện) tìm ra các lỗi sau, đã sửa theo test đỏ trước:

- Giao diện: đợt việc mới làm thanh đầy khi phần cũ đã xong hết; phần hỏng bị ẩn vì trùng tên phần xong từ trước; nhóm chờ đang mở tự đóng khi câu lý do đổi; nhóm chờ không có mũi tên; "chờ người dùng bấm Chạy" bị câu "sau: ..." che (TC-TALLY-13 tới 15).
- Phần máy: đóng app lúc người dùng vừa nhắn thì thợ không được bảo làm tiếp mà vẫn có thể bị tính là xong (TC-WAIT-21, 22); phần người dùng đã Dừng lại thành xong sau khi mở lại app (TC-WAIT-23); "Làm tiếp" phần bị từ chối vì đủ 12 thợ luôn hỏng lại (TC-WAIT-24).
- `orchestra_routine` hỏng vì thợ giả xong nhanh hơn nhịp gửi khung hình, không phải lỗi của app. Lời giao có chữ "LÂU" thì thợ giả làm nửa giây.

Còn để lại (P3): thợ đang đóng phiên sau khi ghi sổ bị coi là chờ chỗ và nhả lượt nặng (`conductor/seats.rs`, `lacks_program`). Hậu quả là lý do chờ sai một lúc, không có hai việc nặng chạy cùng lúc.

Đã đóng gói và cài trên máy nhà 29/12 19:09 (03df3b0be). Lệnh, chạy trong `rust/apps/desktop/src-tauri`: `cargo tauri build --config tauri.bundle.json --bundles nsis` (thiếu `--config` thì gói mang giao diện và phần lõi cũ). Cài khi `pixel-agents.exe` cũ còn chạy thì tệp đó không được thay.

## Đợt tối ưu (29/12 tối, phiên cc-c1f6598f): 7baba07c7..0792deb72, đã đóng gói và cài trên máy nhà 29/12 21:35

- Phần không có commit mới: lệnh kiểm qua và cây sạch thì xong, kèm ghi chú; còn tệp chưa commit thì hỏng (TC-DONE-01). Luật cũ trong `limits.rs` đổi theo.
- Kế hoạch có `"replaces": ["j12"]`: khi được cho chạy, thẻ cũ chưa bắt đầu hoặc đã hỏng/dừng rời danh sách, `after` nối sang thẻ mới (TC-TWICE-04). Phần đang chạy không bị đụng.
- Thợ chạy ưu tiên thấp (`pa-os/src/load.rs`, TC-LOAD-03). CPU từ 90% trong 10 giây thì không mở thêm thợ, thả khi còn 75% trong 5 giây, giữ tối đa 3 phút; chưa ai chạy thì vẫn mở một (TC-LOAD-01, 02, TC-WAIT-25).
- `CLEAR_AT` 180 nghìn xuống 140 nghìn; gửi cập nhật mỗi 250 ms; một `Service` InstaBox cho cả app; ledger quét repo yên và overlap mỗi 15 phút.
- Giao diện: phần đã bỏ hoặc làm lại nằm trong một dòng mờ (TC-TALLY-16).

Lệnh (danh4, trong `rust/`): `cargo test -p pa-orchestra -p pa-server -p pa-services` 0 (1744 đạt, ở 1639370f1); tại 0792deb72 `cargo test -p pa-orchestra` 0 (493), clippy 4 gói `-D warnings` 0, fmt 0. Windows: `cargo test -p pa-os --lib load` 0. Danh3 (`webview-ui/`, ở b7389a4c4): tsc, vitest (2456), eslint, build đều 0. Ổ `/` của danh4 dễ đầy: `cargo clean -p` bốn gói trước khi chạy.

Chưa đo: mức CPU và token thật sau khi cài; chưa nhìn dòng gom mới trên app thật.

---

# HANDOFF: az-engine (Orchestra, phần máy)

Bàn giao cũ của việc khác (Agent Board, 10/2026) từng nằm ở file này: `git show f8a56af0:HANDOFF.md`.

## Mục tiêu

Trong Orchestra không phần việc nào đã giao được nằm im không ai thấy, bị đói lượt, bị làm hai lần, hay hiện "đang chạy" khi chưa có chương trình. Chỉ sửa `rust/**` và `openspec/changes/orchestra-open-desk/tasks.md`.

## Trạng thái

Xong cả 5 mục, nhánh `cloud/danh4-az-engine`, chỉ commit tại máy, chưa push. Nền so sánh: a7bc18863. Việc trong tasks: 7.30 tới 7.36.

1. Chỗ trống về thợ chờ lâu nhất; phần chỉ tính là chạy khi thợ có chương trình.
2. Việc nặng chưa có chương trình không giữ lượt nặng, không bị nêu là đang chạy.
3. Đã sửa mọi mục trong danh sách dưới. Phần nào đang chờ cũng có lý do trong `waits`.
4. Giao trùng (đúng y tên hoặc đúng y lời giao, bỏ qua hoa thường và khoảng trắng): nhạc trưởng được nhắc một lần cho mỗi phần đang mở, kế hoạch vẫn giữ.
5. Thợ đang giữa lượt mà 20 phút không có dấu hiệu gì: nhạc trưởng được báo một lần. Lệnh đang chạy, lệnh nền, câu hỏi đang mở, máy vừa ngủ dậy đều không tính là im.

Lệnh kiểm (chạy trong `rust/`, Linux, Rust 1.100.1):

| Lệnh                                                                     | Mã thoát             |
| ------------------------------------------------------------------------ | -------------------- |
| `cargo fmt --all --check`                                                | 0                    |
| `cargo clippy -p pa-orchestra -p pa-server --all-targets -- -D warnings` | 0                    |
| `cargo test -p pa-orchestra -p pa-server --no-fail-fast`                 | 101: 991 đạt, 1 hỏng |

Test hỏng duy nhất: `pa-server --test orchestra_routine`. Nó hỏng y hệt ở a7bc18863 (đã build riêng ở thư mục khác để chắc). Thợ giả làm xong quá nhanh nên bài test không kịp thấy trạng thái "running". Không sửa vì ngoài phạm vi.

Agent soát diff: không có P0, 2 P1, 4 P2, 4 P3. Đã sửa hết, trừ một ý trong P3: giờ bắt đầu của phần bị đặt lại khi thợ phải chờ chỗ sau lúc mở lại app.

## Đã thử

- Để `exited` luôn chờ chia chỗ → hỏng 2 test cũ (chương trình xin ghi sổ phải mở lại ngay) → chỉ nhường khi có thợ chờ lâu hơn hoặc lượt nặng đã có người giữ (`yields`).
- Build bản cũ chung thư mục build với bản mới → cargo lấy nhầm bản mới, test xanh giả → phải dùng `CARGO_TARGET_DIR` riêng.
- `cargo` ở `/usr/local/bin` là script `sh`, làm mất biến `CARGO_BIN_EXE_pa-fake-claude` → gọi thẳng `bin` của toolchain.

## Ràng buộc

- Không đổi so với đề bài. Không sửa `webview-ui/**`, không push, không đổi giao thức.
- Test cũ: `tests/checklist.rs` cho mỗi thợ mẫu một thư mục riêng (trước đó chung `/tmp/x`, nay lý do "giữ thư mục chung" là đúng). Phần kiểm giữ nguyên. `fake_claude` hiểu thêm hai lời của app.

## Câu hỏi mở và điều chưa kiểm

- Chưa chạy trên Windows, chưa chạy với claude/omp thật, chưa build `pa-desktop`. Trên Windows nên thử: 3 thợ và 5 phần, xem thứ tự và lý do chờ; đóng app giữa lượt rồi mở lại; máy ngủ rồi dậy.
- Việc nặng đang chờ người dùng trả lời vẫn giữ lượt nặng; các phần khác ghi rõ là đang chờ câu trả lời đó.
- Tổng không có công cụ `drop_work`: phần giao trùng của Tổng do người dùng dừng.
- Phần của agent con (không phải thợ) vẫn tuỳ mô hình gọi lại sau câu "Máy này đã có chỗ".
- Lưu ngay khi chia chỗ (mục 19) không có test riêng.

## Danh sách đã rà: đường đi của một phần việc, từ kế hoạch tới báo cáo

Số dòng theo commit 02a533d9, đường dẫn tính từ `rust/crates/pa-orchestra/src/`.

| #   | Chỗ                                              | Lỗi                                                                                                                                                         | Loại                        |
| --- | ------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------- |
| 1   | `conductor/assign.rs:122`, `:172`                | Việc nặng chưa có chương trình vẫn giữ lượt nặng và bị nêu là "máy đang chạy việc nặng"                                                                     | đói, sai trạng thái         |
| 2   | `conductor/assign.rs:122`, `service/tree.rs:303` | Tổng giao phần "heavy" cho dự án: dự án giữ lượt nặng tới khi thợ xong, thợ làm phần nặng lại chờ dự án: khoá chết                                          | treo                        |
| 3   | `conductor/seats.rs:55`                          | Bỏ (1) thì hai việc nặng đang chờ chỗ có thể cùng được chỗ: chỗ phải xét lượt nặng                                                                          | hệ quả của 1                |
| 4   | `service/tree.rs:291`                            | Lượt dùng chung thư mục đi theo thứ tự danh sách, không theo ai chờ lâu                                                                                     | đói                         |
| 5   | `service/tree.rs:304`, `conductor/assign.rs:487` | Việc nhẹ vượt việc nặng không giới hạn, và đổi chỗ cả lúc thợ đang bận: việc nặng mất lượt mãi                                                              | đói                         |
| 6   | `conductor/assign.rs:185-190`                    | Không nói lý do khi: chờ lượt nặng, thư mục có thợ khác, thợ còn phần ở máy khác, thợ đang hỏi hoặc bận, đứng sau việc khác, chờ bấm Chạy, chờ máy          | không lý do                 |
| 7   | `conductor/assign.rs:186`                        | "X đang làm Y" trong khi Y còn chờ chỗ                                                                                                                      | sai trạng thái              |
| 8   | `service/tree.rs:281-283`                        | Phần "add" ghép vào việc còn chờ chỗ bị ghi là đang chạy ngay                                                                                               | sai trạng thái              |
| 9   | `service/tree.rs:350`                            | Mở lại app (hoặc bản lưu cũ): phần ghi "run" mà thợ còn chờ chỗ thì vẫn hiện đang chạy                                                                      | sai trạng thái              |
| 10  | `service/tree.rs:298`                            | Dừng một phần chưa có chương trình không trả việc gì để làm: vòng lặp dừng, thợ đứng trước trong danh sách chờ thư mục đó không được gọi tới lần có tin sau | treo                        |
| 11  | `service/tree.rs:171`, `:326`                    | Đủ 12 thợ: phần của dự án không có ai nhận, không báo, chờ mãi; chỉ Tổng được báo                                                                           | treo                        |
| 12  | `conductor.rs:1751`                              | Chương trình vừa thoát tự mở lại, không xét chỗ: chen trước thợ chờ lâu hơn                                                                                 | đói                         |
| 13  | `conductor.rs:2308`                              | Mất phiên cũ lúc mở lại: phiên mới chỉ nghe "làm tiếp việc đang dở", không biết việc gì                                                                     | mất việc                    |
| 14  | `service/tree.rs:279`, `conductor/assign.rs:418` | Phần ghép không có giờ nhận (0): khi nó thành việc chính thì được coi là chờ lâu nhất                                                                       | đói                         |
| 15  | `conductor.rs:2108`                              | Giao lại đúng việc còn mở: không ai nói cho nhạc trưởng biết                                                                                                | làm hai lần                 |
| 16  | `conductor/watch.rs:35`                          | Thợ đứng giữa lượt không có dấu hiệu gì: không ai được báo                                                                                                  | treo                        |
| 17  | `conductor/assign.rs:172`                        | Việc nặng đang chờ người dùng trả lời vẫn được nói là "đang chạy"                                                                                           | sai trạng thái              |
| 18  | `service/overview.rs:78`                         | `read_work` ghi thợ "đang làm" khi thợ còn chờ chỗ                                                                                                          | sai trạng thái              |
| 19  | `service.rs:1333`                                | Trạng thái đổi lúc chia chỗ không được lưu ngay                                                                                                             | sai sau khi tắt đột ngột    |
| 20  | `conductor.rs:388`                               | "Giữ máy thức" không tính việc của thợ: máy ngủ giữa việc                                                                                                   | treo                        |
| 21  | `conductor/assign.rs:608`                        | Đóng app giữa lượt, thợ làm tiếp và xong nhưng báo cáo bị bỏ, phần hiện là hỏng                                                                             | sai trạng thái, làm hai lần |
| 22  | `conductor/assign.rs:338`                        | Việc nặng ghép "add" vào việc nhẹ chạy cùng lúc với việc nặng khác                                                                                          | sai lượt                    |
| 23  | `service/tree.rs:291`                            | Việc nặng cần cả lượt nặng lẫn thư mục chung: hai thứ không bao giờ trống cùng lúc                                                                          | đói                         |

Đã xem, không phải lỗi: phần đứng sau phần hỏng (`give_up_after`), xoá thợ đang có việc (`end_jobs_of`),
thư nhạc trưởng gửi thợ (`hear`, từ chối khi không còn ai giữ), tin chưa tới (`News`, gửi lại hai lần), phần ở
máy khác mất liên lạc (`lost_contact` lúc mở app), kế hoạch chờ lúc tắt app (được xét lại khi máy chủ mở, `reconcile`),
bộ nhớ thấp (không giữ thợ; phần của agent con có ghi lý do và được gọi lại mỗi giây).

---

# Handoff: canvas — nhìn 5 giây biết cái gì chạy, cái gì chờ, xong tới đâu (lane PAGE)

Cập nhật: 2026-12-29 · Claude Code trên máy cloud danh3 · nhánh `cloud/danh3-az-page` · chỉ commit trong máy, **chưa push**

## Mục tiêu

Người dùng nhìn canvas 5 giây là biết, với mỗi nhạc trưởng: cái gì đang chạy thật, cái gì chờ và chờ gì, cả việc xong tới đâu. Lane này chỉ sửa `webview-ui/**`.

## Trạng thái

Cả 6 mục đã làm, có test:

1. Phần `run` mà thợ chưa có chương trình (`queued`) hiện là chờ ("chờ chỗ chạy") ở danh sách, ô terminal, thẻ canvas và khung chat bên phải (`unplaced()` trong `company/canvas/tasks.ts`). Engine gửi `wait` + `waits` cũng hiện đúng.
2. Dòng đầu: `xong/tổng`, rồi "N chạy · N chờ · N hỏng · +N mới". Không đếm phần đã dừng, và phần hỏng đã được giao lại (cùng tên, đang mở hoặc đã xong).
3. Phần chờ gộp theo lý do, lý do nói một lần, bấm để mở.
4. Phần đang chạy ghi đã chạy bao lâu, n/m bước, "im N phút" khi thợ không hiện gì mới từ 15 phút.
5. Cùng tên mà mở hơn một lần: "trùng N", nhóm chờ ghi "có trùng". Bỏ bằng nút × có sẵn.
6. `**đậm**` trong khung chat bên phải hiện đậm (tách chuỗi thành phần tử React, không chèn HTML).

Ngoài yêu cầu: thẻ nhỏ (màn hẹp) ghi `xong/tổng · chạy · chờ` thay cho "N con đang chạy".

## Đã thử

| Cách                                      | Kết quả                                                               | Vì sao                                           |
| ----------------------------------------- | --------------------------------------------------------------------- | ------------------------------------------------ |
| Đổi `run` → `wait` chỉ trong `taskGroups` | thẻ con trên canvas vẫn ghi "đang chạy"                               | đổi tại nguồn (`useConductors`) và trong `Panel` |
| Dòng đếm trên ô một dòng                  | thu nhỏ canvas bị cắt đúng chỗ số chờ                                 | cho xuống dòng                                   |
| Loại mọi phần mới khỏi tổng               | đợt toàn phần mới: xong 1 phần là thanh đầy 100% (react-reviewer, P1) | khi tất cả đều mới thì tính hết                  |

react-reviewer: 1 P1, 2 P2, 1 P3 — đã sửa cả bốn (commit `b3163bd3`). Bản sửa đó không được rà lại.

## Ràng buộc

Đã so với đầu việc, không đổi: không sửa `rust/**`, `core/**`; không thêm dependency; không animation lặp (TC-LIGHT-01 xanh); không timer nhanh hơn cái đã có (dùng `useNow` 30 giây); không push.

## Câu hỏi mở — trường còn thiếu (cho lane engine)

- `OrchestraJob` không có **thời điểm giao**. "+N mới" do trang tự nhớ (localStorage `pixel-agents.seen-parts`): lần nhìn đầu không có gì mới; sau đó phần lạ tính là mới trong 1 giờ. Trình duyệt khác, hoặc vừa xoá bộ nhớ, thì không thấy.
- Không có **lần cuối thợ làm gì**. "im N phút" suy từ `steps`, `chat`, `proofs`, `startedAt`; không đánh dấu khi không biết được: con của chính nhạc trưởng (không có `to`), thợ đang có con chạy, thợ mở cmd (`screen`), thợ đang hỏi.
- Lý do chờ chỉ là chữ: trang đổi tiền tố "máy đang chạy " thành "chờ máy: ". Engine đổi câu thì chỉ mất phần rút gọn.

## Giới hạn đã biết

- Sau 1 giờ, phần mới nhập vào tổng nên thanh có thể lùi lúc đó.
- Phần trùng đang **chạy** không có × trong danh sách (chỉ phần chờ và phần đã qua); dừng ở ô terminal.
- Trên 375 px thẻ nhỏ chỉ có số, không có lý do chờ; lý do nằm trong "Danh sách việc".

## Commit

`c588493f`, `5dde6641`, `4943e1e2`, `e7748a1d`, `b3163bd3`, và commit của file này.

## Lệnh đã chạy (lần cuối, ở `webview-ui/`)

| Lệnh                                                         | Exit |
| ------------------------------------------------------------ | ---- |
| `npx tsc -b`                                                 | 0    |
| `npx eslint src/company/canvas src/orchestra test`           | 0    |
| `npx prettier --check src/company/canvas src/orchestra test` | 0    |
| `npx vitest run` (219 file, 2450 test)                       | 0    |
| `npm run build`                                              | 0    |

Chromium headless (`/usr/bin/chromium`, điều khiển qua CDP, socket giả để ngoài repo, dữ liệu 40 phần như người dùng tả) ở 1440, 768, 375: không cuộn ngang, không lỗi JavaScript.

## Chưa kiểm

- Không chạy với server thật, không chạy E2E, không xem trên Windows, điện thoại thật.
- Không có test tự động (môi trường test không có DOM) cho: nhóm đang mở vẫn mở khi danh sách đổi chỗ; hiệu ứng trượt sau khi mở nhóm; `useAdded` lưu vào localStorage.

## Cần xem trên Windows

- Để canvas thu nhỏ: đọc được dòng đếm và hai dòng "Đang làm" / lý do chờ trên ô nhạc trưởng.
- Mở một nhóm chờ, đợi một phần đổi trạng thái: nhóm vẫn mở, các dòng không nhảy.
- Giao thêm việc khi đang chạy: hiện "+N mới", thanh không lùi.
- Thợ chạy test dài hơn 15 phút: "im N phút" có gây hiểu nhầm không.
