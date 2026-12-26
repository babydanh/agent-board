# Design

## Approaches

|                         | Choice                                   | Trade-off                                                 |
| ----------------------- | ---------------------------------------- | --------------------------------------------------------- |
| A (approved 2026-12-27) | Fork Templum, add Orchestra to it        | canvas and terminals at once; a large code base to follow |
| B                       | Take only its canvas and terminal crates | cleaner; rewrites much that exists                        |
| C                       | Keep the web page, tune it               | least work; still a web page                              |

## Decisions

- Orchestra code sits in its own modules; upstream files change as little as possible, to take later releases.
- **Frame cost**: Templum draws the window as one view, so any change redraws it. The cap is applied where a
  painted terminal is re-armed (`grid.rs`): the focused terminal at once, others after 100 ms.
- **Hidden** is a saved flag per block, not a closed terminal. Hidden terminals are never re-armed.
- Templum's own agent, updater and HTTP API are off in this build.

## Gate 1, first measure (Windows, 2026-12-27, PC at about 50% CPU from other work)

- Open and still, one terminal: 4.1% of a core, 96 MB private; minimised: 3.4%, 95 MB.
- `--bench` (20 terminals, 5 flooding): 89% of a core, 404 MB private, p95 37 ms.
- Mixed, far and zoom benches: 39-84% of a core, 171-177 MB private, p95 47-70 ms.
- The 16.7 ms bar was not met. The window was not in front and the PC was busy, so this is not a verdict:
  repeat with the PC idle and the window in front, before task 3 starts. Vietnamese typing is still untested.
