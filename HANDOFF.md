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

| Lệnh | Mã thoát |
|---|---|
| `cargo fmt --all --check` | 0 |
| `cargo clippy -p pa-orchestra -p pa-server --all-targets -- -D warnings` | 0 |
| `cargo test -p pa-orchestra -p pa-server --no-fail-fast` | 101: 991 đạt, 1 hỏng |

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

| # | Chỗ | Lỗi | Loại |
|---|---|---|---|
| 1 | `conductor/assign.rs:122`, `:172` | Việc nặng chưa có chương trình vẫn giữ lượt nặng và bị nêu là "máy đang chạy việc nặng" | đói, sai trạng thái |
| 2 | `conductor/assign.rs:122`, `service/tree.rs:303` | Tổng giao phần "heavy" cho dự án: dự án giữ lượt nặng tới khi thợ xong, thợ làm phần nặng lại chờ dự án: khoá chết | treo |
| 3 | `conductor/seats.rs:55` | Bỏ (1) thì hai việc nặng đang chờ chỗ có thể cùng được chỗ: chỗ phải xét lượt nặng | hệ quả của 1 |
| 4 | `service/tree.rs:291` | Lượt dùng chung thư mục đi theo thứ tự danh sách, không theo ai chờ lâu | đói |
| 5 | `service/tree.rs:304`, `conductor/assign.rs:487` | Việc nhẹ vượt việc nặng không giới hạn, và đổi chỗ cả lúc thợ đang bận: việc nặng mất lượt mãi | đói |
| 6 | `conductor/assign.rs:185-190` | Không nói lý do khi: chờ lượt nặng, thư mục có thợ khác, thợ còn phần ở máy khác, thợ đang hỏi hoặc bận, đứng sau việc khác, chờ bấm Chạy, chờ máy | không lý do |
| 7 | `conductor/assign.rs:186` | "X đang làm Y" trong khi Y còn chờ chỗ | sai trạng thái |
| 8 | `service/tree.rs:281-283` | Phần "add" ghép vào việc còn chờ chỗ bị ghi là đang chạy ngay | sai trạng thái |
| 9 | `service/tree.rs:350` | Mở lại app (hoặc bản lưu cũ): phần ghi "run" mà thợ còn chờ chỗ thì vẫn hiện đang chạy | sai trạng thái |
| 10 | `service/tree.rs:298` | Dừng một phần chưa có chương trình không trả việc gì để làm: vòng lặp dừng, thợ đứng trước trong danh sách chờ thư mục đó không được gọi tới lần có tin sau | treo |
| 11 | `service/tree.rs:171`, `:326` | Đủ 12 thợ: phần của dự án không có ai nhận, không báo, chờ mãi; chỉ Tổng được báo | treo |
| 12 | `conductor.rs:1751` | Chương trình vừa thoát tự mở lại, không xét chỗ: chen trước thợ chờ lâu hơn | đói |
| 13 | `conductor.rs:2308` | Mất phiên cũ lúc mở lại: phiên mới chỉ nghe "làm tiếp việc đang dở", không biết việc gì | mất việc |
| 14 | `service/tree.rs:279`, `conductor/assign.rs:418` | Phần ghép không có giờ nhận (0): khi nó thành việc chính thì được coi là chờ lâu nhất | đói |
| 15 | `conductor.rs:2108` | Giao lại đúng việc còn mở: không ai nói cho nhạc trưởng biết | làm hai lần |
| 16 | `conductor/watch.rs:35` | Thợ đứng giữa lượt không có dấu hiệu gì: không ai được báo | treo |
| 17 | `conductor/assign.rs:172` | Việc nặng đang chờ người dùng trả lời vẫn được nói là "đang chạy" | sai trạng thái |
| 18 | `service/overview.rs:78` | `read_work` ghi thợ "đang làm" khi thợ còn chờ chỗ | sai trạng thái |
| 19 | `service.rs:1333` | Trạng thái đổi lúc chia chỗ không được lưu ngay | sai sau khi tắt đột ngột |
| 20 | `conductor.rs:388` | "Giữ máy thức" không tính việc của thợ: máy ngủ giữa việc | treo |
| 21 | `conductor/assign.rs:608` | Đóng app giữa lượt, thợ làm tiếp và xong nhưng báo cáo bị bỏ, phần hiện là hỏng | sai trạng thái, làm hai lần |
| 22 | `conductor/assign.rs:338` | Việc nặng ghép "add" vào việc nhẹ chạy cùng lúc với việc nặng khác | sai lượt |
| 23 | `service/tree.rs:291` | Việc nặng cần cả lượt nặng lẫn thư mục chung: hai thứ không bao giờ trống cùng lúc | đói |

Đã xem, không phải lỗi: phần đứng sau phần hỏng (`give_up_after`), xoá thợ đang có việc (`end_jobs_of`),
thư nhạc trưởng gửi thợ (`hear`, từ chối khi không còn ai giữ), tin chưa tới (`News`, gửi lại hai lần), phần ở
máy khác mất liên lạc (`lost_contact` lúc mở app), kế hoạch chờ lúc tắt app (được xét lại khi máy chủ mở, `reconcile`),
bộ nhớ thấp (không giữ thợ; phần của agent con có ghi lý do và được gọi lại mỗi giây).
