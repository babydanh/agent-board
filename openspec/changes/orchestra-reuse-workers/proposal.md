# Reuse workers instead of counting them

## Why

The owner, 2026-12-29: "bỏ hẳn đi [max thợ] và biết tái sử dụng ... có cái nhãn rõ để nó còn biết xài, biết clear dọn để chạy lại".

Five limits hold work back today: 12 workers at work and 40 in all per project (`service/tree.rs`), 5 at work over all projects and one single "<name> 2" beside a busy worker (`service/beside.rs`), and 3 programs at once (`CONDUCTORS_AT_ONCE`, route.json `conductors`, 1 to 8). A conductor sees only the names of its workers, so it cannot tell who knows what, and names such as "general-purpose" say nothing.

## What changes

- No limit by number. Only the machine holds work back: processors (`load.rs`) and free memory. Starts are spaced so that a queue does not start all at once.
- A worker at rest is taken before a new one is made.
- Each worker carries a label: what it is for, what it did last, whether it is free.
- Before other work, a worker gets a clean session (notes kept) and a clean copy of the repository on the present code. Nothing not committed or not merged is ever lost.

## Contract between the lanes

- `conductors: 0` in the limits means "no limit"; it is the default. 1 to 8 stay valid.
- `Orchestra.knows?: string` on a worker: at most 80 characters, no secret, for example `Hợp đồng, quyền tệp`.
