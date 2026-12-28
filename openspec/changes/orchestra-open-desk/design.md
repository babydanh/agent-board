# Design

## What is there (read it first)

- Places: `pa-orchestra/src/conductor/seats.rs` (`seat`, `refuse_busy`, `waits_for_seat`), `conductor.rs` (`may_spawn`, `write`, `spawn`), `service.rs` (who calls `seat`).
- Asking: `permission.rs` (`needs_user`, `needs_user_even_so`), `conductor.rs` near `self.consent.asks()`, `conductor/consent.rs`; the switch today is `ask_plan` in `service.rs` and means two things at once.
- Words to the programs: `prompt.rs`; flags: `process.rs` (`NARROW_FLAGS`, `shared_arguments`, `guard_settings`).
- Log of a tile: messages `openLog` / `log` in `core/src/orchestra.ts`, `webview-ui/src/company/canvas/Tile.tsx`, `richLines.ts`, `Rich.tsx`; the lasting record `~/.pixel-agents/record/<id>.md`.
- Questions: `webview-ui/src/company/canvas/needs.ts`, `NeedsPage.tsx`, `NeedsYou.tsx`, `answerHere.tsx`, `src/orchestra/Ask.tsx`. The desk grows out of these; do not build a second one beside them.

## Decisions

- D1 Places count workers only. A worker whose program waits for the owner's answer does not count. Conductors (head, project, stand-alone) start at once when spoken to. Memory shortage may delay a worker, never a conductor.
- D2 A message sent while a conductor is in a turn is accepted at once, shown as received, and read by the program as soon as it can take it. A pending question never disables the box: words typed there are a message, not the answer.
- D3 `full_rights` (default on, kept in the settings file; an old file without it means on) decides about commands; `ask_plan` keeps deciding only about pressing a plan. With full rights only these ask: push to a shared or unnamed branch, merge on the forge, deploy, publish, secret files. What destroys work stays refused. The rule for merging a part's branch stays as it is without full rights.
- D4 Trace: one append-only NDJSON file per conductor and worker, `~/.pixel-agents/trace/<id>.ndjson`: at, tool, what was run, folder, exit code, duration, output. Output is cut at 64 KiB per command with head and tail kept and the cut said; a file is rolled at 20 MiB, two kept. Secrets are masked with the filter the records already use, before writing. It is written off the event path so a slow disk never holds a turn, and read by page, never whole.
- D5 A real cmd (Claude Code itself in the tile) becomes available to workers as it is for conductors, opened when its turn is over; the drawn log stays the default because it is lighter.
- D6 The desk is built from one list, `DeskItem` = question | permission | plan | choice | page, each with project, who asks, since when, a stable id. `choice` is a last message that offers A / B / C while its conductor rests; read it with the parser the tiles already use. The engine keeps the list, so it is there after a restart.
- D7 "Hỏi lại" sends a message to the asker about the item and leaves the item open. The asker must answer and may change its options. When the program is blocked inside AskUserQuestion, the question is answered with the owner's counter-question and told to ask again, and the item stays on the desk as "đang trả lời bạn" until the new one comes.
- D8 Lavish: a program writes `.lavish/<name>.html` in its project and names it in a fenced block `lavish {"file","title","question"}`. The app shows it on the desk inside a sandboxed frame (`sandbox="allow-scripts"`, no same origin), served by the engine from the project's `.lavish/` only: real path checked, no `..`, no link out, html/css/js/images only, own CSP without network. No browser window is ever opened by itself; a button opens it.
- D9 Skills: remove `Skill` from what is denied; the head keeps its other denials. Prompts say: use skills, brainstorm and design first when the request is open, and bring every open decision to the owner through AskUserQuestion with 2-3 choices, never as text that waits.
- D10 A worker at rest is a low placeholder card with its memory. The tile header gets a visible bin; removal waits 10 s with "Hoàn tác". "Dọn thợ đã xong" removes those that are done, merged and clean, and lists what it keeps and why.

## Risks

- More conductors at once cost RAM (about 50 to 200 MB each): they still leave after ten idle minutes, one tenth of that when memory is short.
- A page made by a program is untrusted: D8 is a security boundary and gets its own review.
- The trace may hold private output: it stays on this computer, is masked, is never sent over a shared link.
