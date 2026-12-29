# HANDOFF: az-engine (Orchestra, phần máy)

Bàn giao cũ của việc khác (Agent Board, 10/2026) từng nằm ở file này: `git show f8a56af0:HANDOFF.md`.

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
| 11 | `service/tree.rs:171`, `:326` | Đủ 12 thợ (hoặc thiếu "to"): phần của dự án không có ai nhận, không báo, chờ mãi; chỉ Tổng được báo | treo |
| 12 | `conductor.rs:1751` | Chương trình vừa thoát tự mở lại, không xét chỗ: chen trước thợ chờ lâu hơn | đói |
| 13 | `conductor.rs:2308` | Mất phiên cũ lúc mở lại: phiên mới chỉ nghe "làm tiếp việc đang dở", không biết việc gì | mất việc |
| 14 | `service/tree.rs:279`, `conductor/assign.rs:418` | Phần ghép không có giờ nhận (0): khi nó thành việc chính thì được coi là chờ lâu nhất | đói |
| 15 | `conductor.rs:2108` | Giao lại đúng việc còn mở: không ai nói cho nhạc trưởng biết | làm hai lần |
| 16 | `conductor/watch.rs:35` | Thợ đứng giữa lượt không có dấu hiệu gì: không ai được báo | treo |
| 17 | `conductor/assign.rs:172` | Việc nặng đang chờ người dùng trả lời vẫn được nói là "đang chạy" | sai trạng thái |
| 18 | `service/overview.rs:78` | `read_work` ghi thợ "đang làm" khi thợ còn chờ chỗ | sai trạng thái |
| 19 | `service.rs:1333` | Trạng thái đổi lúc chia chỗ không được lưu ngay | sai sau khi tắt đột ngột |
| 20 | `conductor.rs:388` | "Giữ máy thức" không tính việc của thợ: máy ngủ giữa việc | treo |

Đã xem, không phải lỗi: phần đứng sau phần hỏng (`give_up_after`), xoá thợ đang có việc (`end_jobs_of`),
thư nhạc trưởng gửi thợ (`hear`, từ chối khi không còn ai giữ), tin chưa tới (`News`, gửi lại hai lần), phần ở
máy khác mất liên lạc (`lost_contact` lúc mở app), kế hoạch chờ lúc tắt app (được xét lại khi máy chủ mở, `reconcile`),
bộ nhớ thấp (không giữ thợ; phần của agent con có ghi lý do và được gọi lại mỗi giây).
