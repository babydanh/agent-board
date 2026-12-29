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

| Cách | Kết quả | Vì sao |
|---|---|---|
| Đổi `run` → `wait` chỉ trong `taskGroups` | thẻ con trên canvas vẫn ghi "đang chạy" | đổi tại nguồn (`useConductors`) và trong `Panel` |
| Dòng đếm trên ô một dòng | thu nhỏ canvas bị cắt đúng chỗ số chờ | cho xuống dòng |
| Loại mọi phần mới khỏi tổng | đợt toàn phần mới: xong 1 phần là thanh đầy 100% (react-reviewer, P1) | khi tất cả đều mới thì tính hết |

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

| Lệnh | Exit |
|---|---|
| `npx tsc -b` | 0 |
| `npx eslint src/company/canvas src/orchestra test` | 0 |
| `npx prettier --check src/company/canvas src/orchestra test` | 0 |
| `npx vitest run` (219 file, 2450 test) | 0 |
| `npm run build` | 0 |

Chromium headless (`/usr/bin/chromium`, điều khiển qua CDP, socket giả để ngoài repo, dữ liệu 40 phần như người dùng tả) ở 1440, 768, 375: không cuộn ngang, không lỗi JavaScript.

## Chưa kiểm

- Không chạy với server thật, không chạy E2E, không xem trên Windows, điện thoại thật.
- Không có test tự động (môi trường test không có DOM) cho: nhóm đang mở vẫn mở khi danh sách đổi chỗ; hiệu ứng trượt sau khi mở nhóm; `useAdded` lưu vào localStorage.

## Cần xem trên Windows

- Để canvas thu nhỏ: đọc được dòng đếm và hai dòng "Đang làm" / lý do chờ trên ô nhạc trưởng.
- Mở một nhóm chờ, đợi một phần đổi trạng thái: nhóm vẫn mở, các dòng không nhảy.
- Giao thêm việc khi đang chạy: hiện "+N mới", thanh không lùi.
- Thợ chạy test dài hơn 15 phút: "im N phút" có gây hiểu nhầm không.
