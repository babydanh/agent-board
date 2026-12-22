# Design

## Facts proven on 2026-12-22 (Claude Code 2.1.355, real CLI against a local mock API)

`claude -p --input-format stream-json --output-format stream-json --verbose --permission-prompt-tool stdio`; one JSON object per line. Sample: `contract/orchestra/claude-stream.jsonl`.

- Subagent start: `system/task_started` {task_id, tool_use_id, description, subagent_type}. Subagents run in the background and in parallel.
- Subagent lines: `assistant`/`user` events with `parent_tool_use_id` = that tool_use_id; `system/task_progress` gives a short description.
- Subagent end: `system/task_notification` {tool_use_id, status}.
- Questions and permissions: `control_request` {request_id, request:{subtype:"can_use_tool", tool_name, input, tool_use_id}}; reply on stdin with `control_response`. `AskUserQuestion` is answered with `updatedInput.answers = {question: label}`.
- `TaskCreate`/`TaskUpdate` are DISABLED in this mode: waiting jobs cannot come from them.
- Not signed in: a `result` with `is_error` and text "Not logged in".
- The user's own settings may default to bypassPermissions, so the mode is always passed explicitly.

## Process life

- No process while idle. A message starts `claude` (`--session-id` first time, `--resume` after) in the project folder; more messages go to the same stdin.
- After a `result` with no running subagent and no open question, stdin closes after 60 s without a new message. A subagent finishing after `result` makes Claude start another turn by itself, so the process must stay while any subagent runs.
- Spawned argv-only, in a kill-on-close job; Stop kills the tree. App exit kills all.
- Env: `CLAUDECODE` and `CLAUDE_CODE_*` session variables of a parent session are removed; nothing else is read, logged or stored.

## Plan and edges

The appended system prompt tells the conductor to: do small work itself; split separate parts into at most 3 parallel subagents; run parts that touch the same file one after the other; ask with AskUserQuestion before merge, push or deploy; and, before splitting, print one fenced block:

```plan
[{"id":"1","title":"Sửa lưu đội hình","after":[]},{"id":"2","title":"Soát lại","after":["1"]}]
```

with each Agent call's `description` equal to the title. The block makes `wait` jobs and edges and is hidden from the chat. A subagent with no plan entry still becomes a job; its `after` is the set of jobs that finished last before it started (parallel starts share it). Bad JSON is ignored.

## When it asks

Permission mode and rules must give exactly: normal reads, edits, tests and local commits run without a prompt; `git push`, `git merge`, `gh pr merge`, deploy commands, and reading or writing secret files (`.env*`, credentials) raise a question. The lane proves the chosen flags with the mock (`ask` rules in `--settings`, else server-side answer to `can_use_tool`). Never `bypassPermissions`. The command patterns are a convenience for the user, not a security boundary; say so in the code. The user's hooks and deny rules stay active.

## Wire (WebSocket `/ws/orchestra`)

Types: `core/src/orchestra.ts` (this change owns it). Both sides test against `contract/orchestra/*.json`. It is separate from the Board's asyncapi socket on purpose: that socket pushes multi-MB ledger snapshots.

- Updates carry a whole `Orchestra` without logs, at most 10 per second each. A job's log is sent only while a client has it open.
- Limits: 64 KB per client frame, 16 sockets, 500 log lines per job, 2 KB per line, 40 jobs and 200 chat items kept per conductor (running and asking jobs are never dropped).
- Auth: same token cookie/query, Origin and loopback Host checks as the Board (`pa-server/src/auth.rs`). Bind 127.0.0.1 only.

## Persistence

`~/.pixel-agents/orchestra.json` (atomic write; tests use a temp home): conductors, session ids, chat, finished jobs. Logs stay in memory. A job running when the app died reads `stopped` at the next start. A corrupt file is renamed, never overwritten.

## Page

Vite entry of its own; React, no Tailwind, no xterm, no pixel-office code; fonts bundled. The prototype is the visual truth. Text log is plain text, never HTML. DOM nodes + SVG edges.

## Targets

Installer has no Node. RAM of the app's own process with 4 idle conductors is measured, and compared with 142 MB (Rust Board). No claim before measuring.
