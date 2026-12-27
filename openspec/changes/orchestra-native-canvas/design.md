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

## Stage 4: how the window meets the engine

- **Two programs.** The engine stays the Orchestra server (`pixel-agents orchestra --port 3198`), the window is a
  client of its `/ws/orchestra`. The window can close, hide or crash while the work goes on.
- **Finding it.** The engine writes `~/.pixel-agents/orchestra-server.json` (port, pid, token; this user only) once
  it answers, and takes it away when it stops. The token is never logged. One engine for a home: the lock on
  `orchestra.json` refuses a second one, so the old app and the new window never both write it.
- **Goal** (4.3): the plan block may be an object with `goal` and `parts`; a bare list still works.
- **Proof** (4.4): what the app saw, not what a worker says: each run of the part's check with its exit code and the
  end of its output, here or in a cloud machine's transcript, and pictures the report names that are in the
  worker's folder. At most 20 a job, over all attempts, with secrets hidden. A read-only link shows none.
- **Habits** (4.5): `habit.ask` makes the conductor write the correction down as one block, shown as
  `orchestra.habit`. Only `habit.keep` writes it, with the user's text: a rule in `.claude/rules/` or a skill in
  `.claude/skills/` of the project, never committed by the app. An older one of the same name needs `replace`.
- **Routines** (4.6, 4.7): a new commit in the project, or the hour, wakes one. Its script runs in the project's
  folder: nothing printed ends it, another exit code than 0 is a failed run, anything printed goes to a worker of
  its own in a new session. A run by hand always asks the model, since that is the part to try. A failed run takes
  the right to run alone away again. Other events (a mail, a red build) are left to the hourly script.
- Left as they are: `link` as a proof (nothing the app can check itself), and proof of the short-lived subagents
  of a conductor without workers, whose part has no check.

### Workers of one repository

A worker that is alone in a repository works in its folder. When a plan names several that change files,
or one is there already, each new one gets a worktree
of its own (`.claude/worktrees/orchestra-<id>`, branch `orchestra/<id>-<time>`) that stays with it, so
none waits for another's folder or commits on the
branch the user has open. One that only checks stays in the folder and is told the branches. A part
that goes on from work not merged yet is told which branch to merge first. Neither the conductor nor a
worker makes worktrees: a commit elsewhere is not seen by the app, and the job counted as failed.

A part's check is run whole or not at all: one over 1000 characters or of several lines is asked for again.
