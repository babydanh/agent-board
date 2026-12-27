# Handoff: cmd in the tiles of jobs (task 7.3)

Cập nhật: 2026-12-27 · bởi: claude (danh4) · nhánh: cloud/danh4-cmd-o-tho · OpenSpec: orchestra-native-canvas

## Mục tiêu

Ô của một việc (thợ) trên canvas Orchestra có công tắc "cmd / log" như ô của nhạc trưởng: cmd là shell thật, gõ được, mở ngay trong worktree của việc đó. Việc chạy trên máy cloud thì cmd là shell trên đúng máy đó, trong worktree của việc.

## Trạng thái

- Xong: 7.1, 7.2 (commit 8d7c296a9) và 7.3 (commit f20a1749, nhánh `cloud/danh4-cmd-o-tho`), gồm cả việc ở máy nhà lẫn việc trên cloud.
- 7.3 chạy thế nào:
  - `terminal.list` / `terminal.start` có `jobId` tuỳ chọn. Không có `jobId` thì chỉ là shell của nhạc trưởng.
  - Việc ở máy nhà: mở ở worktree của việc, hoặc thư mục của thợ làm việc đó (thợ làm một mình thì đó chính là thư mục dự án). Worktree mất: "Worktree của việc này không còn". Con không có worktree riêng: "Việc này không có worktree riêng".
  - Việc trên cloud: `fleet.cloud` có thêm `taskShell` (`rust/crates/pa-services/src/fleet/cloud.rs`), dùng lại `instabox ssh` mà Board mở cmd cloud. Nó đọc worktree trong sổ việc của `cloud-giao` trên máy, rồi `terminal.rs` chạy lệnh ssh đó trong terminal của engine. Máy đang ngủ thì được đánh thức, như Board.
  - `terminal.start` có hàng đợi riêng (`client.rs`), nên lúc chờ máy cloud thức vẫn gõ được ở ô khác.
  - Shell của một việc tắt khi việc đó hoặc nhạc trưởng bị xoá.
- Kiểm 2026-12-27 trên danh4 (Rust 1.100.1), mã thoát thật:

| Lệnh                                                       | Mã      | Kết quả                              |
| ---------------------------------------------------------- | ------- | ------------------------------------ |
| `cargo test -p pa-orchestra --no-fail-fast`                | **101** | 1 test đỏ có từ trước, xem dưới      |
| `cargo test -p pa-server terminal`                         | 0       |                                      |
| `cargo test -p pa-server --test orchestra_terminal`        | 0       | 7/7; lệnh trên chỉ lọc theo tên test |
| `cargo test -p pa-services --lib fleet`                    | 0       |                                      |
| `cargo clippy -p pa-orchestra -p pa-server -- -D warnings` | 0       | thêm `--all-targets`, pa-services: 0 |
| `cargo fmt --all -- --check`                               | 0       |                                      |
| `vitest run`, `tsc -b`, `eslint .` (trong `webview-ui`)    | 0, 0, 0 | 2285/2285                            |
| `openspec validate orchestra-native-canvas --strict`       | 0       |                                      |

- Test đỏ: `two_workers_in_one_folder_take_turns` (`rust/crates/pa-orchestra/tests/service.rs`). Trả `pa-orchestra` về đúng HEAD cũ vẫn đỏ. Commit 547ef39a cho hai thợ của một kho chạy song song, còn test này vẫn đòi chúng chờ nhau. Chưa sửa vì ngoài phạm vi 7.3.
- Chạy thật (Chromium ẩn, trang đã build, engine thật với claude giả): bấm cmd ở ô việc, gõ `pwd; echo xin-$((40+2))` ra đúng worktree của việc và `xin-42`; ô không có worktree hiện lý do và nút "Mở lại"; không ô việc nào tự mở shell.
- Chưa thử: cmd của việc trên một máy cloud thật (danh4 không có `instabox`); mới kiểm bằng máy giả chạy đúng script và đúng dòng lệnh. Chưa thử trên Windows.
- **Chưa đẩy được nhánh**: `git push` → mã 128, GitHub trả 403. `GH_TOKEN` trên danh4 đọc được repo nhưng thiếu quyền ghi (Contents: write). Commit chỉ có trong worktree trên danh4.
- Tiếp theo: cấp quyền ghi cho token rồi chạy `git push origin HEAD:refs/heads/cloud/danh4-cmd-o-tho`; sau đó thử hai mục trên ở máy người dùng.

## Đã thử

| Cách                                   | Kết quả | Vì sao / bằng chứng                                                                                                |
| -------------------------------------- | ------- | ------------------------------------------------------------------------------------------------------------------ |
| Truyền `moved` qua hàm của ô có `memo` | hỏng    | Ô không vẽ lại nên giữ bản cũ, ô kéo trước nhảy về; giờ đọc qua ref `places` trong `BoardCanvas.tsx`               |
| Gắn vào tmux của việc như Board        | bỏ      | Đó là màn hình của agent, không phải shell; `taskShell` mở shell riêng cạnh nó                                     |
| Chạy test bằng `rustc` của danh4       | hỏng    | `/usr/local/bin/rustc` là script `sh`, làm rơi `CARGO_BIN_EXE_…` có dấu gạch; đặt `bin` của toolchain lên đầu PATH |
| xterm trong khung bị `scale`           | chạy    | `scaledPointer.ts` đổi toạ độ chuột; đừng bỏ                                                                       |

## Ràng buộc đang có

- Viết test trước, thấy đỏ đúng lý do rồi mới viết code (nguồn: người dùng).
- Nhẹ: mỗi PowerShell tốn khoảng 39 MB, nên không tự mở shell cho ô việc (nguồn: đo 2026-12-28).
- Lời trong code và commit bằng tiếng Anh; chữ trên giao diện bằng tiếng Việt, ngắn (nguồn: người dùng).
- Không đẩy `main`, không force push, không mở hay gộp PR. Chỉ đẩy nhánh `cloud/...` của việc này (nguồn: người dùng).
- Không in, ghi hay commit token, địa chỉ máy, email. Repo này công khai.
- danh4 còn khoảng 5 GB đĩa: đặt `CARGO_PROFILE_DEV_DEBUG=0` và `CARGO_PROFILE_TEST_DEBUG=0`, chỉ build `pa-orchestra` và `pa-server`, không build `pa-desktop`. Còn dưới 1 GB thì dừng. Không đụng thư mục, tmux khác trên máy.

## Ràng buộc thay đổi lần này

- không đổi (đã so).

## Kiểm trước khi báo xong

`cargo test -p pa-orchestra`, `cargo test -p pa-server terminal`, `cargo clippy -p pa-orchestra -p pa-server -- -D warnings`, trong `webview-ui`: `vitest run`, `tsc -b`, `eslint`. Ghi mã thoát thật vào mục Trạng thái.

## Câu hỏi còn mở

- Test `two_workers_in_one_folder_take_turns`: bỏ, hay đổi sang trường hợp hai việc cùng đụng một tệp?
