# Handoff: cmd in the tiles of jobs (task 7.3)

Cập nhật: 2026-12-28 00:50 · bởi: claude · nhánh: feat/orchestra · OpenSpec: orchestra-native-canvas

## Mục tiêu

Ô của một việc (thợ) trên canvas Orchestra có công tắc "cmd / log" như ô của nhạc trưởng: cmd là shell thật, gõ được, mở ngay trong worktree của việc đó. Việc chạy trên máy cloud thì cmd là shell trên đúng máy đó, trong worktree của việc.

## Trạng thái

- Xong: 7.1 và 7.2 (commit 8d7c296a9). Ô nhạc trưởng là shell thật (`webview-ui/src/company/canvas/TileCmd.tsx`, `webview-ui/src/orchestra/terminal/screen.ts`), kéo được bằng thân ô. `vitest run` 2283/2283.
- Đang dở: không có.
- Tiếp theo, đúng thứ tự:
  1. Engine: `terminal.list` và `terminal.start` nhận thêm `jobId` tuỳ chọn. File: `rust/crates/pa-orchestra/src/contract/terminal.rs`, `rust/crates/pa-server/src/orchestra/terminal.rs`, `core/src/orchestra.ts`, mẫu trong `contract/orchestra/features/`. Có `jobId` của việc ở máy nhà: mở trong worktree của việc; worktree không còn thì trả câu lỗi rõ ràng, không lặng lẽ mở ở thư mục dự án. `terminal.list` không có `jobId` chỉ trả shell của nhạc trưởng.
  2. Việc trên cloud: dùng lại đường engine đã có để nói chuyện với máy (`rust/crates/pa-server/src/orchestra/machines/`, và cách Board mở cmd cloud: `webview-ui/src/company/fleet/CloudTerminal.tsx`). Không dựng đường kết nối mới. Không làm được gọn thì dừng ở bước 1, 3 và ghi lý do vào file này.
  3. Trang: `TileCmd` nhận `jobId`; `Tile.tsx` hiện công tắc cho ô việc. Mặc định của ô việc vẫn là log, shell chỉ mở khi người dùng chọn cmd.

## Đã thử

| Cách                                   | Kết quả | Vì sao / bằng chứng                                                                                  |
| -------------------------------------- | ------- | ---------------------------------------------------------------------------------------------------- |
| Truyền `moved` qua hàm của ô có `memo` | hỏng    | Ô không vẽ lại nên giữ bản cũ, ô kéo trước nhảy về; giờ đọc qua ref `places` trong `BoardCanvas.tsx` |
| xterm trong khung bị `scale`           | chạy    | `scaledPointer.ts` đổi toạ độ chuột; đừng bỏ                                                         |

## Ràng buộc đang có

- Viết test trước, thấy đỏ đúng lý do rồi mới viết code (nguồn: người dùng).
- Nhẹ: mỗi PowerShell tốn khoảng 39 MB, nên không tự mở shell cho ô việc (nguồn: đo 2026-12-28).
- Lời trong code và commit bằng tiếng Anh; chữ trên giao diện bằng tiếng Việt, ngắn (nguồn: người dùng).
- Không đẩy `main`, không force push, không mở hay gộp PR. Chỉ đẩy nhánh `cloud/...` của việc này (nguồn: người dùng).
- Không in, ghi hay commit token, địa chỉ máy, email. Repo này công khai.
- danh4 còn khoảng 5 GB đĩa: đặt `CARGO_PROFILE_DEV_DEBUG=0` và `CARGO_PROFILE_TEST_DEBUG=0`, chỉ build `pa-orchestra` và `pa-server`, không build `pa-desktop`. Còn dưới 1 GB thì dừng. Không đụng thư mục, tmux khác trên máy.

## Ràng buộc thay đổi lần này

- Thêm: các mục về danh4 và repo công khai ở trên.

## Kiểm trước khi báo xong

`cargo test -p pa-orchestra`, `cargo test -p pa-server terminal`, `cargo clippy -p pa-orchestra -p pa-server -- -D warnings`, trong `webview-ui`: `vitest run`, `tsc -b`, `eslint`. Ghi mã thoát thật vào mục Trạng thái.

## Câu hỏi còn mở

- không
