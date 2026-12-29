# Handoff: orchestra-open-desk

## Mục tiêu

Làm trọn change này (proposal, design, spec, tasks cùng thư mục) trong một đêm, không cần chủ dự án trả lời. Chủ dự án đã duyệt làm a-z ngày 2026-12-29 và đang ngủ.

## Trạng thái

- Code xong mục 1 đến 6, đã đẩy lên `cloud/danh4-open-desk` (nền `feat/orchestra`, 1d8f7474). Chưa mở PR, chưa gộp.
- Mục 7: xong 7.1, 7.3, 7.4. **7.2 chưa đạt**: CPU lúc bận tăng 23 đến 30 %, RAM riêng lúc bận tăng 27 %, quá mức 10 % (số ở tasks.md). Mức tuyệt đối nhỏ, khoảng 0,1 ms mỗi lệnh và 1 MB; đã giảm hai lần rồi dừng. Chủ dự án quyết: chấp nhận, hay làm tiếp.
- Chưa thử: Claude Code thật và omp thật (chỉ mock API), Windows, cửa sổ `pa-desktop` (máy này không build được), E2E Playwright.

## Cách làm

- Phiên chính giữ kế hoạch, file chung và việc gộp; việc code và soát giao cho subagent, file không chồng nhau. Làm theo thứ tự nhóm 0 → 7; nhóm 3 và 4 chạy song song được sau 4.1.
- Máy có 4 nhân, 7 GB RAM, đĩa còn ít: một bản build cargo mỗi lúc, `CARGO_TARGET_DIR` và cache đặt ở `/data`; đĩa còn dưới 1,5 GB thì dọn thư mục build của chính việc này.
- Commit hẹp sau mỗi mục và đẩy ngay lên đúng nhánh cloud của worktree, để đứt giữa chừng không mất.
- Gặp ngã rẽ: chọn cách nhẹ và ít code hơn, ghi vào "Quyết định" dưới đây, làm tiếp. Kẹt một mục sau 3 vòng: ghi lại, sang mục khác.

## Ràng buộc đang có

- Không mở PR, không gộp, không đẩy nhánh khác, không force, không đụng main. Không stash, reset --hard, clean, restore.
- Không gọi Claude/omp thật để thử, chỉ dùng mock API có sẵn trong repo. Không đụng phiên tmux của việc khác.
- Không thêm dependency. Không in, không ghi giá trị khoá hay token; không ghi địa chỉ máy vào code, log, giao diện.
- Chữ trên app: tiếng Việt, ngắn. Comment trong code: tiếng Anh. Giao diện giữ kiểu hiện có (tối, gọn, mặt phẳng màu), chữ dễ đọc.
- Hỏi trước khi push nhánh chung, gộp trên GitHub, deploy, publish, đọc file bí mật: giữ nguyên, kể cả khi bật Toàn quyền.
- Commit không có dòng Co-Authored-By.

## Ràng buộc thay đổi lần này

- "Toàn quyền" tách khỏi "hỏi trước khi chạy kế hoạch" và mặc định bật (chủ dự án yêu cầu).

## Đã thử

- 2026-12-29: giao việc CRM cho Claude thật bằng lời dặn mới → chia việc sau 22 giây, 0 lần tự đọc file.
- 2026-12-29: Salesbot "Đợi chỗ" trong khi hai thợ chờ trả lời → do `seat()` tính cả thợ đang chờ và cả nhạc trưởng.

## Quyết định

- Mục 1: ô cài đặt "Nhạc trưởng cùng lúc" đổi thành "Thợ cùng lúc", vì con số đó giờ chỉ đếm thợ; tên trường trên dây giữ nguyên.
- Mục 1: khi app tắt lúc câu vừa gõ chưa tới chương trình, câu đó được giữ lại và gửi khi mở lại.
- Gỡ một `expect(dead_code)` thừa ở `pa-os/src/terminal.rs`: nó làm clippy đỏ trên Linux, không đổi hành vi.
- Mục 2: "Hỏi trước khi làm" đổi tên thành "Hỏi trước khi chạy kế hoạch" vì giờ nó chỉ còn nghĩa đó. Đẩy nhánh app tự tạo cho một phần: có Toàn quyền thì không hỏi, tắt thì hỏi như cũ.
- Mục 2: `.env.example/.sample/.template` không tính là file bí mật; khoá ssh thì có. `ls`, `test -f`, `git check-ignore` trên `.env` không đọc nội dung nên không hỏi.
- Mục 2: màn hình thật do chính Claude Code so theo mẫu, nên ba lệnh vẫn hỏi thừa ở đó: `npm publish --dry-run`, `vercel logs`, `cat .env.example`. Đổi công tắc chỉ có tác dụng với màn hình thật ở lần mở sau; chương trình ngầm thì ngay.
- Mục 2: công cụ của omp mà app không đọc được nội dung (`github` ghi, ghi vào địa chỉ `://`) vẫn hỏi cả khi có Toàn quyền.
- 5 test `pa-server` đỏ sẵn trên máy Linux này, có từ bản gốc (không do change này): `orchestra_routine` 1, `orchestra_sessions` 4. Mỗi lần kiểm so với đúng danh sách này.
- `rustc` của máy là script bọc `sh`, làm rơi biến `CARGO_BIN_EXE_*` có dấu gạch; phải gọi thẳng bin của toolchain.
- Mục 3: vết ghi mỗi lệnh một dòng khi lệnh xong. Mã thoát chỉ ghi cho lệnh shell và khi chương trình nói rõ. Đĩa quá chậm thì bỏ bớt lệnh nhưng ghi rõ đã bỏ bao nhiêu. Gỡ một thợ thì tệp vết còn trên đĩa nhưng app không mở được nữa, giống `record/`. Link chia sẻ chỉ xem không gọi được `trace.*`.
- Mục 3: output quá dài mà Claude Code tự lưu ra tệp thì vết đọc tệp đó, chỉ khi nó nằm trong thư mục `tool-results`.
- Mục 3: cmd của thợ mở lúc nghỉ thì không giữ chỗ; đang làm một lượt thì giữ. Trang "Vết" có nút "Làm mới", không tự hỏi máy chủ liên tục.
- Mục 3: cmd của thợ không nạp cài đặt riêng của người dùng, nên chỉ chuyển tiếp việc người dùng đã chấp nhận cảnh báo toàn quyền từ trước; chưa chấp nhận thì Claude Code vẫn hỏi.
- Mục 4: danh sách của Bàn trả lời tính từ trạng thái thật mỗi lần có thay đổi; `desk.json` chỉ giữ giờ bắt đầu chờ, "Để sau" và câu hỏi lại. Lời xin phép mất khi tắt app vì chương trình hỏi nó cũng đã tắt; câu hỏi, kế hoạch, lựa chọn, trang thì còn.
- Mục 4: hỏi lại một người đang kẹt chờ: chương trình nhận câu hỏi lại dưới dạng từ chối kèm lời, để nó trả lời rồi hỏi lại. omp chỉ báo cho mô hình "không", nên gửi thêm câu đó thành tin nhắn. Người hỏi chỉ trả lời bằng lời thì mục cũ ở lại kèm lời đó để người dùng quyết.
- Mục 4: A/B/C viết trong lời chỉ tính cho nhạc trưởng đang nghỉ; lời của thợ đi về dự án giao việc. Câu hỏi hiện trong cmd thật thì trả lời ngay ở cmd, không vào bàn.
- Mục 4: "Chạy" kế hoạch vẫn bấm ở chính kế hoạch (cần chọn nơi chạy từng phần); bàn chỉ nhận "Bỏ". Đẩy nhánh của một phần (`job.consent`) nằm chung hàng chờ nhưng không có "Hỏi lại", "Để sau".
- Mục 4: trang lavish phục vụ dưới tên bí mật, đổi mỗi lần mở app; chỉ html, css, js, ảnh, tối đa 8 MB; mở tab riêng vẫn bị `sandbox` như trong khung.
- Botkeep `code_security_review` không hỗ trợ Rust và không đọc được TSX của khung trang (lỗi cú pháp của công cụ): coi như chưa kiểm bằng Botkeep; thay bằng một lượt soát an toàn riêng.
- Test `company::broker::…peers_that_drop_at_once…` đỏ một lần khi máy tải nặng, chạy riêng 30/30 xanh; file đó không sửa.
- Mục 4 sau lượt soát an toàn: "Mở riêng" mở một trang của app có khung bên trong, vì ở tab trần trang có thể tự chuyển sang địa chỉ khác. Phím tắt bị bỏ qua 0,7 giây khi mục trên bàn tự đổi. Tin gõ vào màn hình thật được lọc ký tự điều khiển. Lời xin phép của công cụ lạ hiện tên công cụ và toàn bộ tham số.
- Toàn quyền hỏi thêm: đẩy thẻ phiên bản, `heads/main`, mọi `gh workflow run`, `gh api` ghi vào nhánh/tệp/bản phát hành, `vercel` qua pnpm/yarn/bun, `changeset`/`lerna`/`semantic-release`, `gem push`, `terraform destroy`, `kubectl delete`, công cụ GitHub ghi thẳng vào nhánh chung, và tệp chứa khoá (`.npmrc`, `.netrc`, `.pem`, `.key`, `gh auth token`).
- Mục 5: chương trình ngầm nhìn thấy kỹ năng của người dùng nhờ `--plugin-dir <thư mục Claude>`; cài đặt và hook riêng của họ vẫn không nạp nên khởi động không chậm hơn (đo ~170 ms), lời gửi mô hình tăng từ 60 KB lên 75 KB với 126 kỹ năng. Kỹ năng nằm trong plugin cài từ chợ thì chưa có. Tài khoản riêng không có kỹ năng thì lấy của tài khoản thường.
- Mục 6: gỡ thợ và "Dọn thợ đã xong" không xoá tệp, worktree hay nhánh nào; những thứ đó vẫn nằm trong danh sách "Dọn được" cạnh đó và có cổng kiểm riêng. Đếm ngược 10 giây nằm ở trang: đóng trang thì không gỡ gì; thợ vừa nhận việc trong lúc chờ thì ở lại.
- Mục 6: thợ chưa làm việc nào, lượt cuối lỗi, đang mở cmd, hay nằm trong thư mục không có git thì giữ lại kèm lý do. Tệp trong `.lavish/` và `.claude/worktrees/` không tính là việc chưa commit của thợ.
- Clippy cho cả workspace dừng ở `pa-desktop` vì máy này không build được phần cửa sổ; mỗi lần kiểm chỉ chạy `pa-orchestra` và `pa-server`.
- Mục 7: tin được coi là đã tới khi: chương trình ngầm bắt đầu lượt, hoặc đã nghỉ 5 giây; cmd thật thì từng tin một, lúc nó được gõ vào ô nhập; omp thì ở câu trả lời đầu, chỉ các tin gửi trước lượt đó. omp giữ tin gửi giữa lượt tới cuối lượt là suy từ tên tham số, chưa thử với omp thật.
- Mục 7: thợ còn câu hỏi hay trang chờ trả lời thì không bị dọn. Hai lần bấm trả lời cùng lúc chỉ gửi một.
- Mục 7: danh sách luật đưa cho Claude Code được rút ngắn và có test giữ dưới 18.000 ký tự, vì cả dòng lệnh trên Windows tối đa 32.767. Màn hình thật vì vậy so theo mẫu thô hơn chương trình ngầm.
- Mục 7: Toàn quyền hỏi thêm: script tên `release`, `iex`, `gh run rerun`, đọc `~/.pixel-agents` trừ `attachments`. Đây là nhận dạng theo mẫu, không phải hàng rào an toàn tuyệt đối.
- Không làm (P3): "Dọn thợ" không xem nhánh được tạo ở máy khác; nhánh đó vẫn còn trên origin và trong lịch sử việc.
- Test chập chờn: `a_shutdown_ends_sockets_and_processes_and_frees_the_port` đỏ 2/25 khi máy đầy tải: tiến trình cháu chưa kịp được hệ điều hành thu dọn lúc test hỏi. Change này không sửa đường tắt tiến trình, nhưng chưa chạy bản gốc để đối chiếu. `a_shell_runs_in_the_folder…`, `a_second_service_on_the_same_file…`, `a_session_taken_over_is_checked…` đỏ một lần mỗi cái khi máy tải nặng; hai cái sau chạy riêng 12/12 xanh.

## Khi xong

Tick task kèm lệnh và mã thoát thật, cập nhật file này (xong gì, chưa xong gì, vì sao), commit, đẩy nhánh, rồi chạy `cloud-xong`.

## Câu hỏi mở

- 7.2: chấp nhận mức CPU và RAM lúc bận hiện tại, hay làm tiếp?
