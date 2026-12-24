# Design

Paths: O = `rust/crates/pa-orchestra/src`, S = `rust/crates/pa-server/src/orchestra`, C = `webview-ui/src/company/canvas`.

## Prove first (group 0)

Four facts decide the shape and none is proven. Each is a small throwaway run whose result is written here.

| Question                                                                                                             | If not                                                      |
| -------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------- |
| Does Claude Code accept `control_request/stop_task` for one subagent? (the string is in the binary, never exercised) | Stop a child by telling the conductor; say so on the button |
| Do Claude subagents see MCP tools the app gives the conductor?                                                       | The conductor relays messages                               |
| Does `claude -p` stream-json in tmux on a cloud machine give text the parser reads, and can it be asked questions?   | Read the interactive session's transcript                   |
| Does the Mac mini have the agent, a login and a sleep setting that let it work alone?                                | The Mac runs tests only                                     |

## Approaches

1. **App owns remote children, the engine owns home children (picked).** Home stays the engine's own
   subagents; the app starts, stores and follows remote ones. Smallest change to what works.
2. App owns every child as its own process. One uniform control, but loses the engine's subagents, costs
   a full process per child at home.
3. The conductor drives the machines through shell commands. No app code, but no live text, no switches,
   no reliable record.

## Decisions

- **Placement** is a pure function in `S/machines/route.rs`: child of a child, user's choice, needs home,
  shares files with another child, switches and mode, heavy, free place. It returns machine and reason.
  Shared files also means one after the other, because worktrees do not serialise edits.
- **Record** of children is stored by (conductor, child) with machine, branch, text offset and state, and
  survives a restart. A silent machine is shown as unknown, never as failed or free.
- **Text**: home children keep the 500-line log; the page opens up to 16 logs. Remote text is one long
  `tail` per machine from a stored offset, through the same parser.
- **Mailbox** belongs to the app: ids, at most 500 characters, a rate limit, only between children of one
  conductor. A message is handed over as quoted data, never as an instruction, and is read between steps.
- **Consent**: one press covers the branches named in the plan. A branch added later asks again. Merging
  into the project's branch asks with the list and size of changes; today's silent merge goes away.
- **Clean-up** takes its list from git, not from saved state. It removes a worktree only when it is under
  `.claude/worktrees`, not locked, not in use, without changed or ignored files worth keeping, and its branch
  is merged, and the app's own record says the app made it (sessions outside Orchestra use the same
  names); anything else is listed as "not ours" and kept. Only `worktree remove` and `branch -d`, never the forced forms.
- **Sleep**: home children stop when the computer sleeps, remote ones go on and their messages wait. The app
  asks the system to stay awake while a child works at home, and releases it when the last one ends.
- **Git tree**: one on-demand request per repository (`for-each-ref` and `log --topo-order` with parents),
  cached by the hash of the refs; leaves come from the existing per-branch diff.
- **Motion**: cards move by `transform`, positions come from the layout and are never read from the page
  per frame; wires follow the same values. One check covers reduced motion and a hidden window. Text
  updates never animate height.

## Risks

- `files` and `heavy` are the model's guess: the reason is on the card and the user can change the machine.
- The rules for shell commands are not a sandbox. Remote children run with the machine's own rights.
- The Mac is a personal computer: off by default until the user switches it on.

## Facts found on 2026-12-25

- The Mac answers over SSH and never sleeps on mains power. It has git, tmux, node, gh and uuidgen; it has no
  claude, omp, bun or cargo. Task 4.3 therefore delivers the code and a readiness check that names what is
  missing; the app installs nothing on it. A live run on the Mac waits for the user.
