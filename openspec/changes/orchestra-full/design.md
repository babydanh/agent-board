# Design

## Rules for every feature

- Little text: icons with labels for assistive technology, one short line where a word is needed. Same colours and shapes as `orchestra-app/prototype.html`.
- Lazy: nothing polls or starts before its first use, and it stops when no client looks (terminals: when closed). The app's own process with 4 idle conductors stays under 20 MB.
- Reuse `pa-services` and `pa-domain` by calling them. No Board behaviour changes. If a service drags the Board along, take the smallest pure part.
- Never read, show, log or send a key or token value; only names and states.
- Same socket `/ws/orchestra`, same checks. Types only in `core/src/orchestra.ts`, samples in `contract/orchestra/*.json`, both sides test against them.

## Seams (built first, by one owner)

- Server: `pa-server/src/orchestra/` becomes a folder: `mod.rs` (serve), `socket.rs`, and one file per feature that implements a small trait: which commands it takes, how it answers, what it pushes to a client that opened it, how it shuts down. A feature is built on its first command.
- Page: `webview-ui/src/orchestra/<feature>/`, each loaded with a dynamic import when opened.
- After the seams, a lane touches only its own feature files plus its own lines in the registry.

## Permissions

F1: a merge into the project's main branch still asks; merging a job's own worktree branch into the conductor's working branch does not. F5: a terminal is the user typing, so nothing asks; it is never reachable from a read-only link. F8: giving work to a cloud machine sends code out, so it always asks once with machine and branch named. F11: the link is off until made, shows one conductor, hides ask details and logs of secret-looking text, and can be ended.
