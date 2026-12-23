# Lanes of orchestra-full

## What exists, per feature

Paths are from the repository root; `R/` is `rust/crates/`, `P/` is `webview-ui/src/company/`. Found by reading on 2026-12-23, nothing below was run unless it says so.

### Calling a service of the Board without the Board

Most of `pa-services` is private. The public way in is the in-process host `R/pa-server/src/company/services.rs`:

- `Services::start(list: &str, settings: &pa_services::Settings, handlers: pa_rpc::Registry) -> io::Result<Services>` (:48), `list` like `"usage,library"`: start only what you need
- `.call(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, RpcError>` (:120), method like `"usage.limits"`
- `.on(&self, method: &str, listener: Arc<dyn Fn(&Value) + Send + Sync>)` (:84) for notifications; `.mirror(&self, service: &str) -> Mirror` (:98) for a `$replica`
- `handlers` answer reverse calls: `Registry::new().with(name, Arc<dyn pa_rpc::Service>)` (`R/pa-rpc/src/lib.rs:56,100`)

It opens a private loopback endpoint; dropping `Services` closes it. Start it in `call` or `open`, never in `build`. `R/pa-server/src/orchestra/usage.rs` is a working example.
These services read the REAL user home, not `Config.home` (except `LedgerSettings.home`). A test must never start one that finds real programs or files: use the settings' fields, or a `Config` field.
`pa-orchestra` depends on `pa-os` only and stays so; `pa-server` has everything.

### F1 changes

- Pure step machines, no IO, `R/pa-domain/src/company/work_items/worktree.rs`: `CreateSquadWorktree::new(SquadWorktreeOptions)` (:122), `step(last: Option<&CommandResult>) -> Step<Result<SquadWorktree, String>>` (:186); `RemoveSquadWorktree` (:322, :388) with `Removed | Dirty | Unmerged`; `worktree_on_branch` (:517), `find_on_path` (:534). You write the loop that runs a `CommandPlan`; the Board's is private (`R/pa-services/src/work_items/real_ports.rs:1050`).
- Traps: the base is `origin/main`, fixed: a repository without it fails, and it runs `git fetch` (120 s). Remove never forces, but does `git checkout -- <files>` where only line ends differ. Run `git worktree add` one at a time per repository.
- Another way, not tried: the Agent tool of Claude Code has `isolation: "worktree"`; the conductor's prompt (`R/pa-orchestra/src/prompt.rs`) can ask for it. Prove it against `openspec/changes/orchestra-app/tools/mock_api.py` first. `Job.folder` and `Job.branch` are filled either way.
- Diffs are `pub(crate)` in `R/pa-services/src/projects/` (`diff.rs:73`, `patch.rs:92`, `compare.rs:41`) and tied to the Project tree: copy the recipe. Flags `-c core.quotePath=false diff --no-color --no-ext-diff --no-textconv --find-renames -U3`, against the merge base with the conductor's branch, plus untracked files; 2 MiB, 15 s, 100 untracked.
- Page, no store: `P/projects/projectDiffLines.ts:11` `numberDiffLines`, `projectSyntax.ts:136` `highlightLine`. `ProjectDiffLine.tsx` uses Tailwind: do not import.
- Tests to copy: `R/pa-domain/src/company/work_items/worktree_tests.rs`, `R/pa-services/src/projects/git_fixture.rs`.

### F2 usage (built, the example)

- `usage.limits [force]` of the service `usage`; the only source is `omp usage --json --redact`. It asks back `usage.command` for `{file, args, cwd}`. Cache 60 s, also when forced; 20 s limit; no timer of its own.
- `usedFraction` is 0..1, `resetAt` is ISO text; a window may have no share: unknown, never 0 or 100.
- `company::omp::omp_command` also wants the Board's bridge and PTY files; `orchestra/omp.rs` `command(config)` finds omp without them.

### F3 engines

- `R/pa-domain/src/company/native_launch.rs:302` `resolve_native_launch` finds omp (`OMP_CLI_ENTRY`, else the package `@oh-my-pi/pi-coding-agent` beside the app or in `%APPDATA%/npm`, run by Bun). `orchestra/omp.rs` `command(config)` wraps it: share that function.
- Print mode, pure: `R/pa-domain/src/company/leader/omp.rs`: `leader_args` (:31; it passes `--no-tools`, a conductor must not), `leader_text_from_output` (:68), `LiveReader::on_chunk` (:195). Lines: `message_update.assistantMessageEvent.{type: thinking_delta|text_delta, delta}`, `agent_end.messages[]`.
- With questions and permissions: `R/pa-os/src/omp_bridge/mod.rs`: `OmpBridge::bind(BridgeConfig, Arc<dyn RpcHandler>, mpsc::Sender<Delivery>)` (:444), `send_prompt`, `abort`, `answer_question`, `cancel_question`, `dispose`. Needs omp under a PTY with the extension `server/src/company/ompBridgeExtension.ts` (built to `dist/company-omp-bridge.mjs`, NOT in today's installer: package it through 5.4 or say in `engines.list` that omp cannot ask).
- Bridge events by `k`: `session`, `text`, `tool`, `usage`, `quiescent{idle}` (turn over), `insight{todo?, planMode, subagents[]}`, `error`. RPC `authorize_tool`, `authorize_subagent`, `publish_question`: `R/pa-os/src/omp_bridge/parse.rs:161-368`, `server/src/company/ompBridge.ts:352`. Role `"chat"` gates nothing: do not use it.
- `omp --mode rpc` is used nowhere in this repository; whether it fits is not known.
- Traps: strip `HERDR_*` and `PIXEL_AGENTS_RPC*` from the child's env (`R/pa-server/src/company/runs.rs:306`); the bridge token is a secret; Unix needs a short socket path (`runs.rs:259`); kill the tree with `pa_os::tree::spawn_command` (`R/pa-os/src/tree.rs:94`).

### F4 accounts

- Service `library`: register `.on("library.reply", ..)`, then `call("library.handle", {"socketId","privileged":true,"msg":{"type":"librarySnapshotRequest","section":"accounts","requestId"}})`; the answer is a notification `{socketId, message}` (test at `services.rs:173`). `LibraryAccount` in `core/src/messages.ts:2958`; mails are masked. It runs `claude auth status --json` (10 s) and `agy models` (20 s), and reads `~/.omp/agent/agent.db` without its secret column.
- It knows ONE Claude account, the one of the inherited environment. There is nothing for choosing: set `CLAUDE_CONFIG_DIR` on the child in `R/pa-orchestra/src/process.rs` (it is kept on purpose today, test :290) from a list of folders the user has. Session files live in that folder, so a resume needs the same one: changing the account of a conductor starts a new session.
- omp picks its credential itself; no option per start was found.
- Never open `.claude-acc<N>.xml` or `~/.claude-session-acc.json`: they belong to another tool and hold secrets. File names are fine.

### F5 terminal

- `R/pa-server/src/terminals.rs`: `Terminals::new(Arc<Services>, true)` (:412) with `Services::start("terminal", ..)`; `create(&Spawn{id, file, args, cwd, env}) -> Option<Arc<Session>>`, `dispose`, `dispose_all`; `Session::attach() -> mpsc::Receiver<Frame>` (:200; the first frame is the replay), `write` (:327), `resize` (:337), `on_exit` (:187). Text is UTF-8, not base64. The thinner layer is `R/pa-os/src/pty.rs:296` `PtyHost` (blocking calls).
- Limits: 28 live PTYs, 1000 x 500, 5000 lines kept, starts at 80x24: resize right after.
- Traps: Windows finds no `pwsh` or `claude` by bare name (`R/pa-os/src/conpty.rs:199`, no PATHEXT): give `x.exe` or a full path. The terminal inherits the whole env: remove `CLAUDECODE` and `CLAUDE_CODE_*` as `R/pa-orchestra/src/process.rs` does.
- Page: `@xterm/xterm` 6, `addon-fit`, `addon-webgl`, only by the dynamic import of the tab. Small example `webview-ui/src/share/viewer.ts`; `P/terminalKeys.ts:19`; theme and font size in `webview-ui/src/constants.ts:7,49,50`. `P/fleet/CloudTerminal.tsx` uses Tailwind: read, do not import.

### F6 sessions

- omp files: `pa_domain::company::session_files` `omp_sessions_root` (mod.rs:78), `omp_session_dir_for_folder` (:163), `list_omp_session_files` (files.rs:94, 200 newest), `assert_omp_session_file_in` (files.rs:143) with `pa_server::company::os_fs::OsFs`. No reader of an omp conversation exists; `read_omp_transcript` gives a summary only.
- Claude: `R/pa-server/src/company/claude_log.rs` `claude_projects_root(home)` (:26), `read_claude_transcript_log(id, limit, root)` (:36; whole file, no user lines); check ids with `pa_domain::company::session_log::is_session_log_id`. No lister exists: walk `<root>/*/*.jsonl` by time, read the head only.
- herdr: service `herdr`: `$replica` (agents), `read [paneId, lines]`, `prompt [paneId, text]`; `start []` begins its tasks and `stop []` ends them. Types `core/src/messages.ts:1563`.
- Taking over = `Service::adopt(name, folder, session)` of `R/pa-orchestra/src/service.rs`: the next message resumes that session. Two processes on one session file damage it: refuse a live one (`Session.live`).
- All these readers block: `spawn_blocking`. Tests: `claude_log.rs`, `HerdrSettings` fields.

### F7 history

- Past work of Orchestra: `Service::orchestras()`. Old items are dropped after 40 jobs and 200 lines, the rest is in the Claude session files. No full-text search exists anywhere.
- Ledger: `pa_services::ledger::Ledger::new(Registry::new().hub(), &LedgerSettings{home: Some(home), ..Default::default()})` (`R/pa-services/src/ledger/mod.rs:82`), then `Service::call`: `getView []`, `timeline [minutes]`, `fileHistory [path]`. It opens `<home>/.omp/agent/activity.db` read-only. Never call `sendMessage` or `toolUsage [.., true]`: they write.
- Session search of the library (`libraryStorageSearchRequest`, kind `sessions`, `core/src/messages.ts:4072`) matches folder, name and id only, has no limit and reads every event: heavy.
- Intents and transcripts are not redacted: the pattern to copy is `R/pa-services/src/library/storage.rs:120` `redact_secrets` (`pub(crate)`).

### F8 machines

- Service `fleet`: `call("fleet.cloud", {"method": M, "args": [..]})` (`R/pa-services/src/fleet/mod.rs:556-716`): `readRunningTmux []` (never wakes a machine; map its snake_case), `createTask [machine, repo, slug, prompt, "claude"|"omp"|null]`, `peekAsking [machine, [sessions]]`, `readHistory [machine, session]`, `readDiff [machine, path]`, `wakeMachine`, `cleanTask`.
- Needs the InstaBox command line (`PIXEL_AGENTS_INSTABOX`, else the npm package) and accounts in `~/.config*`; without it the list is EMPTY, not an error: say so.
- Traps: every method but `readRunningTmux` and `peekAsking` may wake a machine, which costs money. 120 s per call. Prompts at most 20,000 characters. The machine works from the remote repository: what is not pushed is not there, and the push itself is part of what the user confirms.
- Tests: `R/pa-services/src/fleet/cloud_tests.rs:74` (fake `Launcher`).

### F9 library

- Service `library`, called like F4 with `section: "skills"`, and `librarySkillPreviewRequest {id, sourceId?}` (first 64 KiB; ask for the list first). Types `core/src/messages.ts:2990, 3084`. `scan(home)` in `R/pa-services/src/library/skills.rs:442` takes a home but is `pub(crate)`.
- Never pass on `libraryClaudeRoleSet`, `librarySkillModeSet`, `libraryAccountLogin`, `libraryMcpCheckRequest`: they write or start programs.
- No store of prompts exists. Claude Code's own prompts are `<home>/.claude/commands/**/*.md` and `<project>/.claude/commands/**/*.md`.

### F10 voice

- `R/pa-server/src/voice_routes.rs`: `VoiceRoutes::new(Arc<Services>)`, `transcribe(&self, audio: &[u8], content_type: &str) -> (u16, Value)` (:126) with `Services::start("voice", ..)`: temporary file, missing key and result are handled. No HTTP route is needed: the sound comes as an upload.
- Key: env `GROQ_API_KEY`, on Windows else the user's environment in the registry. Only `voice.state.ready` leaves the server. Sends the sound to Groq: say so once.
- Page: `P/useVoiceInput.ts:36` has the recorder, but posts to a Board route: copy the recording part, send with `client.upload`. `P/voiceCommands.ts` is pure. Tests: loopback fake through `Settings.groq_url`.
- The page's policy has no `media-src`: recording works, playing back does not.

### F11 share

- `R/pa-server/src/share.rs` shares herdr panes and terminals only, and hides nothing: a conductor needs its own small server here. Copy its rules: 20 links, 8 viewers, 1 minute to 7 days, ended by revoke, time or restart; close codes 4404, 4410, 4429.
- `auth::redact_token_query` (auth.rs:94) for logs; `redact_secrets` as in F7; `auth::is_allowed_ws_origin` (:68).
- No tunnel code exists. The app listens on 127.0.0.1 and refuses other Host names, so a link works on this machine or through a proxy the user set up (Tailscale Serve): say which in the panel.
- NEVER reuse the app's token or its router: the token runs commands as the user. The feature binds its own listener with its own `Router`, serves the same built page (`Config.static_dir`) and answers `/ws/orchestra` read-only: first `{"type":"snapshot","orchestras":[one],"readOnly":true}`, then updates; every command is `refused`. The page hides its own controls when `readOnly` (see "How a lane plugs in").

### F12 desktop

- Folder dialog: `R/pa-services/src/folder_picker.rs:285` `FolderPicker::new()`, `pick() -> Result<String, PickError>` (:312, "" is cancelled), Windows only through PowerShell, 15 minutes. Test seam `with_launcher` (:298). Its title names the Agent Board (:44).
- Images: the agent gets a PATH in the message text. `R/pa-services/src/projects/image.rs:61` `save_prompt_image` is `pub(crate)` (~60 lines to copy): `<home>/.pixel-agents/attachments`, png, jpeg, gif, webp, 10 MiB, older than 7 days removed. `P/promptImages.ts:26-39` `withImagePath`, `imageFiles` are pure. Previews: `data:` only, the policy blocks `blob:`.
- Notifications and start with Windows do not exist yet. The page has no Tauri IPC and is gone when the window closes, so both are Rust in `rust/apps/desktop/src-tauri`: watch `Service::changes()` (`R/pa-orchestra/src/service.rs:143`) and `orchestras()` through a new accessor of `Running`; `tauri-plugin-notification`, `tauri-plugin-autostart` (not installed). `desktop.startWithSystem` needs a hook in `orchestra::Config`.
- Today: `src/server.rs:92` starts `orchestra::serve` on port 3198 or a free one; `capabilities/default.json` has no permissions.

### Helpers the page may import from the Board's page

No Tailwind, store or xterm behind them: `P/clipboard.ts:11`, `P/base64.ts:12`, `P/terminalKeys.ts:19`, `P/promptImages.ts`, `P/longPress.ts:44`, `webview-ui/src/transport/reconnectBackoff.ts:8`. Avoid `webview-ui/src/transport/index.ts` (connects to the Board on import) and `webview-ui/src/components/ui` (Tailwind).

## How a lane plugs in

Built by task 1.2; F2 usage is the working example on both sides.

### Server (`rust/crates/pa-server/src/orchestra/`)

1. Your file `<feature>.rs` already exists: set `build: Some(build)` in its `SPEC` and implement `feature::Feature`. `socket.rs`, `client.rs`, `registry.rs` and `feature.rs` need no edit, and `mod.rs` only for a new `Config` field (step 4). A larger feature puts more files in `<feature>/`.
2. `call(request)` answers `<feature>.<verb>` with `data(value)`, `Ok(Value::Null)` (a bare yes) or `Err("short Vietnamese")`. `open(request, push)` feeds a topic (`<feature>` or `<feature>.<topic>`): first push is the whole state; it is dropped at its next `await` when closed. Params: `request.params::<T>()`, types in `pa_orchestra::contract::<feature>`.
3. Already done for you: built on first use; one client's requests to one feature in order; answers over 256 KB refused (page your lists); uploads bounded at 16 MB and handed over as `request.upload`; shut down with the server and when the last client leaves, unless `busy()` (override it while you hold something running).
4. `build` must start nothing. `Context` gives `config` (home, static dir, programs) and `service` (the conductors). A new program or endpoint is a `Config` field with its default in `Config::new`; `tests/support/orchestra.rs` builds on `Config::new`, so only a fake adds a line there. A feature that panics is answered with a refusal and keeps running.
5. Tests: `tests/orchestra_<feature>.rs` with `#[path = "support/orchestra.rs"] mod support;` (see `orchestra_usage.rs`).

### Page (`webview-ui/src/orchestra/`)

1. Your folder `<feature>/` and your one line in `features.ts`, under your F-number. Keep the comment line above it: it stops merge conflicts.
2. Places: `titleBar`, `createForm`, `conductorTab {label, load}`, `jobTab {label, load}`, `messageBox`, `allView`, `search` (Ctrl K, draw your own window). Props are typed in `features.ts`. Each `load` is a dynamic import of a module with a default export; a part that fails to load or draw is left out.
3. `useGo()({ id, jobId? })` shows a conductor or a job from any part (`sessions.take` replies with the id). `createForm`: fields named `engine`, `account` or `machine` go into the `create` command; `setFolder` fills the folder. `messageBox` renders inside the form: buttons are `type="button"`.
4. Server: `useClient().request('<feature>.<verb>', params)` (no time limit: only a lost connection ends the wait), `useTopic(topic, params, wanted)` (closed while the window is hidden), `useClient().upload(bytes)` then name it in `params.upload`.
5. Read-only link: the page renders no message form, create form, stop, add, rename, remove, answer buttons, title-bar, all-view, tabs or search. A feature adds no check of its own for these; a `messageBox` part never shows because the form does not.
6. Own css file, imported by the part; colours from the variables of `orchestra.css`. A `.tsx` exports only components (eslint): helpers go in a `.ts`.
7. Tests: `webview-ui/test/orchestra/<feature>.test.ts`, with `support.ts` (`connect`, `FakeSocket`); `renderToStaticMarkup` of the view component, no DOM.

### Files of each feature

| Feature | Server | Contract (done) | Page |
| --- | --- | --- | --- |
| F1 changes | `orchestra/changes.rs` | `pa-orchestra/src/contract/changes.rs` | `changes/` |
| F2 usage (done) | `orchestra/usage.rs`, `orchestra/omp.rs` | `contract/usage.rs` | `usage/` |
| F3 engines | `orchestra/engines.rs` | `contract/engines.rs` | `engines/` |
| F4 accounts | `orchestra/accounts.rs` | `contract/accounts.rs` | `accounts/` |
| F5 terminal | `orchestra/terminal.rs` | `contract/terminal.rs` | `terminal/` |
| F6 sessions | `orchestra/sessions.rs` | `contract/sessions.rs` | `sessions/` |
| F7 history | `orchestra/history.rs` | `contract/history.rs` | `history/` |
| F8 machines | `orchestra/machines.rs` | `contract/machines.rs` | `machines/` |
| F9 library | `orchestra/library.rs` | `contract/library.rs` | `library/` |
| F10 voice | `orchestra/voice.rs` | `contract/voice.rs` | `voice/` |
| F11 share | `orchestra/share.rs` | `contract/share.rs` | `share/` |
| F12 desktop | `orchestra/desktop.rs`, `rust/apps/desktop/src-tauri` | `contract/desktop.rs` | `desktop/` |

F1, F3 and F4 also change how a conductor runs (`rust/crates/pa-orchestra`): that crate belongs to lane A.

### Tests

Linux (the cloud machines). `rustc` must be the toolchain's own binary: `/usr/local/bin/rustc` is a shell script that drops variables with a hyphen, and then `env!("CARGO_BIN_EXE_pa-fake-claude")` does not compile.

```sh
export RUSTUP_HOME=... CARGO_HOME=... CARGO_TARGET_DIR=... CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
export PATH=$RUSTUP_HOME/toolchains/1.100-x86_64-unknown-linux-gnu/bin:$PATH
cd rust && cargo test -p pa-orchestra -p pa-server   # never --workspace: pa-desktop needs webkit
cargo clippy -p pa-orchestra -p pa-server --all-targets -- -D warnings && cargo fmt --check
cd ../webview-ui && npx vitest run test/orchestra && npx tsc -b && npx eslint . && cd .. && npm run build:webview
```

Windows (PowerShell, at home):

```powershell
cd rust; cargo test -p pa-orchestra -p pa-server; cargo clippy -p pa-orchestra -p pa-server --all-targets -- -D warnings; cargo fmt --check
cd ..\webview-ui; npx vitest run test/orchestra; npx tsc -b; npx eslint .; cd ..; npm run build:webview
```

`pa-desktop` builds only at home (`cargo test -p pa-desktop`).

### Choices made here

- Usage is read only while its details are open, so an idle app runs nothing (spec "Idle app"). The title-bar button shows the lowest share left once it has been read.
