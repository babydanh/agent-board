# Design

## The page

`useBoardShell` holds the logic that was inside `BoardShell`; `ShellParts` holds its panels, pages and
dialogs. `BoardShell` and `CanvasShell` are two frames around the same parts, so a function cannot
drift between them.

`canvasModel.ts` turns the stores into groups of faces and cards; `canvasLayout.ts` places them. Both are
pure and tested without a browser.

- **Layout.** A session and what hangs from it is an indented tree. Trees stand on a grid of fixed
  columns inside their project, and projects are packed in columns by height. Nothing can overlap,
  because every box has a cell. The layout follows the window size only: opening a panel does not move
  what the user looks at.
- **Folding.** Who works, waits, failed or just finished is in sight. Everybody else rests as a small
  face in a row at the foot of the group; the group can be unfolded, and that is remembered.
- **Camera.** Position and zoom are kept in the browser (`company.canvas.v1`), and fitted again only
  when the window crosses the narrow width.

The conductors come from a second socket, `/ws/orchestra`. A plain Board server has none, so one probe asks
first and the rail button stays away. Orchestra's parts bring styles for bare elements; the build puts
them in `@scope (.orchestra-ui)`, so they cannot reach the Board's.

## The desktop app

```
window ── http://127.0.0.1:3198 ── app process ── /ws/orchestra   conductors, in this process
                                             └── /ws, /terminal, /api/voice, … ── Board engine process
```

- The page talks to one address. The app relays the Board's routes and puts the Board's token, Origin and
  Host in place of its own; the Board's token never reaches the page. Hooks and the agents' routes are
  not relayed.
- The Board is found by its own discovery files and its health route. A live Board that does not answer
  is an error, not a reason to start a second one.
- With none running, the app starts `pixel-agents --engine rust` on 3197, the Board's usual port, so a Board
  started by hand later cannot become a second one either.

### What happens to the agents

The Board's own rules: its omp sessions and Claude or agy runs end with the Board process and can be
resumed ("Thử lại", "Mở lại"); herdr panes go on. The app keeps them and adds no surprise:

| The user                                     | The Board                                          |
| -------------------------------------------- | -------------------------------------------------- |
| closes the window                            | goes on                                            |
| tray "Khởi động lại"                         | goes on; only the conductors start afresh          |
| tray "Thoát", Board started by somebody else | goes on                                            |
| tray "Thoát", Board started by the app       | asks: let the agents go on, stop them all, or stay |

### What still needs Node

The engine and the app do not. These run `node` (`PIXEL_AGENTS_NODE` or PATH) when they are used, as before:
the git guard `fleet/git-guard.mjs`, the fleet tool `instabox.mjs`, node or npm commands that a contract
names as its check, and Claude Code hooks that an earlier Node Board installed. omp itself runs on bun.
