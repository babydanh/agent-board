# One conductor, many children, many machines

## Why

A conductor can split work today, but the user cannot see every child's text at once, cannot stop one
child, starts each session from an empty form, and has no way to clean up what sessions leave behind.
Cloud work is one hand-given task per conductor, without live text, forgotten at restart. The user
approved a clickable mock-up of the whole flow and asked for it from A to Z.

## What Changes

- **See**: the live text of every child, on its card and in a page with all of them side by side.
- **Plan first**: the split is shown (parts, order, machine, model, why) and starts on one press. That
  press is also the consent to push the listed branches; `main` is never pushed.
- **Machines**: home, the cloud machines and the Mac mini, each with a switch and a limit. The app picks
  one per child by fixed rules and shows the reason.
- **Talk**: children of one conductor send each other short messages through the app.
- **Control**: stop, continue or drop one child; switch off a herd or a machine.
- **Sessions**: a new-session form with remembered defaults, a fresh session for the same conductor, and
  a clean-up that removes only merged and clean leftovers after the user saw the list.
- **Failure**: a failed child keeps its reason and a next step on its card.
- **Git tree**: the ledger page becomes a tree of branches, changed files, worktrees and their sessions.
- **Awake**: the computer does not fall asleep while a child works on it.
- **Motion**: GSAP moves cards with their wires, sends children out, and brings merges back.

## Not in this change

Freezing a child mid-step (neither engine offers it: stop, then continue from the last commit), moving a
running child without a restart, starting a child again elsewhere only because its machine is silent.

## Impact

- `rust/crates/pa-orchestra`, `rust/crates/pa-server/src/orchestra`, `rust/crates/pa-services/src/fleet`
- `core/src/orchestra.ts` (additions only), `webview-ui/src/company/canvas`, `webview-ui/src/orchestra`
- New dependency: `gsap` (core and MotionPath, about 37 KB gzip), loaded with the canvas page
