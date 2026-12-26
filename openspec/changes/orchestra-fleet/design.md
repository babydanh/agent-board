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
  shares files with another child, switches and mode, then the cloud first (ORC4): the roomiest
  ready machine; this computer only when no machine is ready, or every one is full and it has a free
  place and memory. It returns machine and reason.
- **Ready** is asked of awake machines only (`S/machines/ready.rs`: repository, a `cloud-giao` that
  can report, over 1 GB free), kept for while a machine sleeps; a name two accounts have is used by
  neither. The user can still pick an unready machine by hand. Only switched-on
  machines count (off until then); a sleeping one is taken for ready; 3 sessions is full
  (`cloud-giao`'s own limit).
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

## Results of the four checks

Run by hand on the cloud machine with `claude` 2.1.354 `--model haiku`, in a throwaway repository
under `/var/tmp`, with `--setting-sources project --strict-mcp-config --no-session-persistence`.
Three of the eight allowed runs were used; the first only said "Not logged in" (the probe had
removed the login variable). omp was not run.

| Question                                                                            | Command                                                                                                                                                                                                                                                                         | What it answered                                                                                                                                                                                                                                       |
| ----------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Does `stop_task` stop one child and leave the others?                               | `claude -p --input-format stream-json --output-format stream-json --verbose --forward-subagent-text …`, two background `Agent` calls `alpha` and `beta`, then on stdin `{"type":"control_request","request_id":"stop-1","request":{"subtype":"stop_task","task_id":<alpha's>}}` | **Yes.** `control_response` `success`; `task_updated` `killed` and `task_notification` `stopped` for alpha and for its running command; beta ran on and ended `completed`. The `task_id` comes from `system/task_started`.                             |
| Do subagents see the app's MCP tools?                                               | same run with `--mcp-config` naming a stdio server with one tool                                                                                                                                                                                                                | **Yes.** Both children found it (through `ToolSearch`) and called it. The server gets `params._meta["claudecode/toolUseId"]`, the id of the call in the stream, whose `parent_tool_use_id` names the child: the app can tell who sent.                 |
| Does stream-json in tmux give text the parser reads, and can it be asked questions? | `tmux new-session -d "tail -n +1 -f inbox.jsonl \| claude -p … --permission-prompt-tool stdio >> out.jsonl"`; turns appended to `inbox.jsonl`                                                                                                                                   | **Yes.** Second turn answered in the same process; a `can_use_tool` request for Bash and one for `AskUserQuestion` came out and the appended `control_response` was taken; reading `out.jsonl` from a stored byte offset gave only what came after it. |
| Has the Mac the agent, a login and a sleep setting?                                 | already checked on 2026-12-25, below                                                                                                                                                                                                                                            | No agent and no login: the Mac is delivered as code and a readiness check.                                                                                                                                                                             |

No fallback is needed for the first three.

## Signing in when the app is opened from the Start menu (ORC3 item 5)

A program started from the Start menu or at boot does not get the variables a terminal sets, so a
login that lives only in such a variable is not seen and every conductor reports `signed_out`. The
app asks `claude auth status` as the page opens, reads only `loggedIn` and `authMethod`, and says in
one line what to do.

The lasting way, proposed: run `claude auth login` once on that computer (from the app's Terminal
page or any terminal). Claude Code then keeps the login in its own store, which every program of
that user reads, however it was started. A user who must use a key variable can set it for their
Windows account, so the Start menu passes it on. The app itself does not ask for, read, copy or
store any key.

## A worker on another machine (12.6)

A worker's part is placed like any other, from its first one (12.17, the user's "cloud first"):
the mode, else the cloud when a machine is ready; only the head's parts to projects stay here.
The app keeps, per worker, the machine, the task's name (its folder, so its path), the session
number and the branch sent back (`workers.json` beside `remote.json`). The next part defaults there.
The session number is chosen by the app (`cloud-giao --session`, `--resume`). A move for any reason
opens a new session, told the notebook and the old branch. The notebook comes home from the
`notes` block of the session's last answer, else its report is put at the top; a part is not over
until that is written.

## Limits, session copies and narrow starts (12.10)

- "Done" for work that names a check: the app must see that very command run (perhaps after a `cd`) and end with code 0, and a new commit. Anything after the command would hide its code, so it does not count.
- Stops: 3 failed runs of the check, the same error 3 times, or 150 tool calls. From then on every request is put to the user; one "allow" starts the counts anew.
- A session over 180k tokens in the middle of work gets `/compact`; one over 100k is turned into notes before other work, or after an hour at rest.
- Copies: `sessions/<id>.jsonl.gz` in the app's data folder, mode 0600, 200 MB in all, oldest removed; written when a program ends and before notes drop a session; put back only when the original is gone.
- Narrow start (workers on Claude only): `--setting-sources project,local --disallowed-tools Skill` (not `--disable-slash-commands`: that also takes `/compact`, checked with claude 2.1.354 against the mock API) with the app's own `ask` and `deny` rules. What it costs: a worker does not get the user's own hooks, permission rules, `~/.claude/CLAUDE.md` or skills. The rules match command text and are not a sandbox. Settings that hold `env` or `apiKeyHelper` keep the start whole. The guard test is `cargo test -p pa-orchestra --test guard -- --ignored` against the mock API.

## A worker's first work goes to the cloud (12.17)

Chosen without asking:

- The project's plan made from work above is no longer run here by itself when a machine may take
  it: the server routes it. What leaves this computer asks for its branch first, listed and pressed
  by the user, so a chain with cloud work takes the press at Tổng plus the branch agreement.
- Mode `cloud` or a machine's name with no machine usable: the plan stays waiting with its button.
- New work for a worker already on a machine is queued behind it under the same name and session.
  Words cannot be put into its running work there, so `add` and `urgent` queue too and the card says
  "Thợ đang làm việc trước, xếp sau".

## Order between sessions on other machines (12.17, after review)

- One press gives one session to each run of neighbouring parts of one worker. A worker met again after another one gets a second session, queued behind its first, so no two sessions wait for each other.
- A part that comes after a stopped or failed one does not start: it fails with "Phần trước không xong".
- The branch of the part before is read when the next one starts, not at the press.
- A group with a part that needs this computer stays here as a whole.
- A reopened session is read from where its transcript stood: `cloud-giao` keeps that place in the job's record and `--tail` gives nothing before it.
