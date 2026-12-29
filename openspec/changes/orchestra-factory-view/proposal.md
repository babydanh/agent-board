# A first screen that says what is done, what runs and what needs the user

## Why

The user (2026-12-29): "giờ nó tùm lum tà la hết lỗi chả biết nào xong nào chưa xong", "sao task nào xong rồi tới đâu rồi nó không nhắc mình". On the canvas the tiles of workers at rest fill the screen, the wires run together, a question is only a number, and parts sent to a machine stop without a word. They chose option A of the mock-up (`mockup.html`).

## What changes

- **Xưởng**, a new first view: a strip with every open question, one band per project with the parts in five stages (chờ, đang làm, ghép và test, soát, xong), and a drawer with everything about a part.
- **Canvas** (now called "Phiên"): wires apart from each other, each worker under the orchestra that leads it, workers at rest folded.
- **Machines**: a part takes along the commits it builds on; one that stopped without finishing is told instead of shown as running.
- **News**: Windows tells what is over, what failed and which question was forgotten.
- A full session writes its notes and starts anew instead of compacting (done in `conductor/memory.rs`).

## Not in this change

No new package, no change to the wire contract unless a field is missing, no automatic gate between stages.
