# The Board as one canvas

## Why

The Orchestra app showed a small new interface next to the Board, and most of what the Board does was
not in it. The user asked for the opposite: keep every function of the Board and its coloured faces,
and redo the whole interface as a canvas.

## What Changes

- A new page, `canvas.html`, on the Board's own client, stores and server protocol. The Board's page
  (`index.html`) stays as it is.
- One canvas: every project a group, every real session its `SessionFace` with name, state, model and
  last line, lines from parents to subagents and squad members, work as cards by its agent. A kanban
  view of the same data.
- The conductors of Orchestra stand on the same canvas with the same faces; their panel opens at the side.
- One message box (the Board's composer), one side panel (the Board's drawer), one icon rail that
  reaches every page. Nothing of the Board is left out: `inventory.md` lists each function, its place and
  its state.
- The desktop app opens this page. The Rust Board engine runs beside it as a process of its own; a
  Board that already runs for the home is used instead.

## Impact

- `webview-ui/src/company/canvas/**`, `useBoardShell.ts`, `ShellParts.tsx`, `vite.config.ts`
- `rust/crates/pa-server/src/orchestra/{board,relay}.rs`, `rust/apps/desktop/src-tauri`
- No message, route or store of the Board changes.
