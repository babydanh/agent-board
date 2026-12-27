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

## Gate 1, second measure (Windows, 2026-12-27, second screen, window without focus, 30 frames a second)

- The benches drew the Templum Agent's pill, which this build leaves off. It looks for `claude` through every folder
  of PATH on each frame. Without it (fork commit `377dc3a`), CPU a frame: mixed 26-27 to 8 ms, far 22 to 7-8 ms.
- Dragging and circling the canvas: 22-24% of a core, against the 25% bar. In front, at the screen's full rate, it was not measured again.
- 20 terminals, 5 flooding: 406-430 MB, against 300. With 4,000 lines of history 355 MB, with 2,000 326-347 MB: the
  default stays 10,000. Everyday canvases (10 to 21 blocks) take 167-178 MB.
- Tried and taken back: mimalloc, fat LTO with one codegen unit, 4,000 lines (no less CPU a frame, more memory).
