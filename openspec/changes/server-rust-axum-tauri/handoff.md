# Handoff: port Agent Board server to Rust (axum) + Tauri

<!-- Read before continuing the branch. Update before reporting done or ending a session. -->

Cập nhật: 2026-12-19 22:50 · bởi: claude (cc-04a211ee) · nhánh: feat/rust-server (worktree V:/pixel-agents.worktrees/rust-server, base = local main, never origin/main) · OpenSpec: server-rust-axum-tauri

## Mục tiêu

Port `server/` (Node/Fastify) to Rust step by step with the inverted strangler of design.md §5 (Rust host first, Node behind it, services move one by one behind TS stubs), then wrap it in a Tauri 2 app. React UI unchanged. See proposal.md.

## Trạng thái

- Xong (all merged --no-ff into feat/rust-server, nothing pushed):
  - P0: 0.1–0.6b done; 0.3 critic review folded into design §5.8. 0.7 deferred (only needed at P3; Playwright runs on cloud only).
  - P1: 1.1 pa-rpc, 1.2 TS rpc client/stubs, 1.3 pa-cli host, 1.6 RPC amendments + review fixes, 1.4 `board-start.ps1 -Engine host|node` (automated part), 1.5 Tauri shell + security fixes.
  - Evidence on the merged tree (2026-12-18): `cargo fmt --check` 0; `cargo clippy --workspace --all-targets --locked -D warnings` 0; `cargo test --workspace` 122 passed; `npm run test:server -- rustRpc.test.ts` 24 passed; `npm run test:contract` 82 passed / 2 skipped both against Node and with `PIXEL_AGENTS_BOARD_CMD=V:/cargo-target/pixel-agents/release/pixel-agents.exe`; `pwsh -File scripts/board-start.test.ps1` all passed; NSIS bundle `V:/cargo-target/pixel-agents/release/bundle/nsis/Agent Board_0.1.0_x64-setup.exe` (35.3 MiB) built by the fix agent.
  - P2 merged 2026-12-19: 2.1 terminal spike (alacritty_terminal 0.26 passes; probe moved to rust/tools/snapshot-probe outside the workspace), 2.2 Rust company-pty-host (security review P1 env-shadowing + P2 size cap + P3 OSC 8 fixed before merge), 2.8a folder picker, voice, usage (reviewer + security-reviewer: no P0-P2).
  - Evidence on the merged tree (4732d231): cargo fmt 0, clippy -D warnings 0, cargo test --workspace 340 passed; server vitest (conformance, rustRpc, terminal, voiceRoutes) 182 passed / 2 skipped; domain-edges 94 edges ok; openspec validate --strict ok; test:contract 82/2 against Node and against the release host with PIXEL_AGENTS_RUST_SERVICES=folderPicker,voice,usage + PIXEL_AGENTS_PTY_HOST.
  - Merged 2026-12-19: 2.8b browser reaper (+ voice/usage review P3 follow-ups; review fixes: no rejecting void calls, reaper.log notification, restart on resync, no redirects, absolute-only PIXEL_AGENTS_REG_EXE / PIXEL_AGENTS_POWERSHELL_EXE) and 2.3 herdr link (review fixes: rescope never rejects, PowerShell quote doubles typographic quotes in Node and Rust, title filter = JS).
  - Evidence on the merged tree (2262e171): cargo fmt 0, clippy -D warnings 0, cargo test --workspace 440 passed; server vitest (conformance, rustRpc, herdrLink, terminal, voiceRoutes, companyCommands) 398 passed / 2 skipped; domain-edges 103 ok; openspec --strict ok; test:contract 84/2 against Node and the release host with folderPicker,voice,usage,reaper,herdr + PIXEL_AGENTS_PTY_HOST.
  - Merged 2026-12-19: 2.4 ledger (review fixes: newest 200k events kept, briefs filtered+sorted before the cap, snapshot re-sent after resync, truncated on either stream, brief reads in spawn_blocking). P2 automated part complete.
  - Evidence on the merged tree: cargo fmt 0, clippy -D warnings 0, cargo test --workspace 506 passed; server vitest (conformance, rustRpc, herdrLink, ledger, terminal, voiceRoutes, companyCommands) 591 passed / 2 skipped; domain-edges 112 ok; openspec --strict ok; test:contract 84/2 against Node and the release host with folderPicker,voice,usage,reaper,herdr,ledger + PIXEL_AGENTS_PTY_HOST.
  - Merged 2026-12-19: 3.1(a) Rust process supervisor library (dc0ff314; review P1 notify_exit-mid-kill + P2s fixed); 3.0 P3 slice plan (75abccd8; design §12b, tasks 3.0b-3.11; 5 critic rounds, last 0 P0/P1). Decision: work-items/squad dispose = Node parity + a wait for the close task (the custom fence produced a new P1 every round); Rust refusing commands after dispose (work_items_disposed) accepted. Evidence after the supervisor merge: cargo fmt/clippy 0, cargo test --workspace 565 passed 1 ignored, supervisor tests 59 x2, openspec ok.
  - Merged 2026-12-19: 3.0b P3 seams (merge of rs/seams on top of 6ae2ceb3; 3 reviews GỘP ĐƯỢC, fix round for 1 P2 + 6 P3: Hub::notify_lossless_close bypasses the lossless budget, ordered-key worker drop-guard on panic, folder_state holds shares() through the lock-file removal, torn rust-instance.lock reclaimed after 5 s like Node, host pid via PIXEL_AGENTS_RPC_HOST_PID instead of process.ppid, failed open throws the original error with cleanup in cause, Giao 3.0b/3.3-3.8 match the real seam types). Evidence on the merged tree: cargo fmt 0, clippy -D warnings 0, cargo test --workspace 618 passed / 1 ignored, release build 0; esbuild 0; tsc --noEmit 0; eslint (47 changed TS files) 0; server vitest (conformance, rustRpc, herdrLink, companyCommands, companyTerminal, voiceRoutes, ledger, rustSlices, companyOwnership, workspaceCompanyHost, companyWorkspaceRegistry, clientMessageHandler, consentFlow) 767 passed / 2 skipped with PIXEL_AGENTS_PTY_HOST; domain-edges 112 ok; openspec --strict ok; test:contract 84/2 against Node and against the release host with the six P2 tokens + PIXEL_AGENTS_PTY_HOST.
  - Merged 2026-12-19: 3.1(b) supervisor swap (c77ed56c; reviews: security P2 resync re-send + correctness P3s, all fixed in a932eecf); 3.1 ticked at 804f0d66 after TC-CONTRACT-SUP-ATTACHED-01. Evidence on the merged tree: cargo fmt/clippy 0, cargo test --workspace 643 passed / 1 ignored, release build 0, tsc 0, server vitest 819 passed / 2 skipped, domain-edges 112, openspec ok, test:contract 84/3 Node and 85/2 release host with folderPicker,voice,usage,reaper,herdr,ledger,supervisor + PTY host.
  - Merged 2026-12-20: 3.4 library (8180b1a7; correctness review blocked on a P1 concurrent settings.json write, fixed in f72da868 with a process-wide lock and a Rust-only tmp name, re-reviewed GỘP ĐƯỢC). Evidence on the merged tree: cargo fmt/clippy 0, cargo test --workspace 742 passed / 1 ignored, release build 0, tsc 0, server vitest 901 passed / 2 skipped, domain-edges 112, openspec ok, test:contract 88/4 Node and 90/2 release host with folderPicker,voice,usage,reaper,herdr,ledger,supervisor,library + PTY host.
  - Lesson 2026-12-20: lanes sharing CARGO_TARGET_DIR=V:/cargo-target/pixel-agents with the integration tree overwrite debug/examples/serve.exe; a conformance run after another lane's build fails with wrong-branch behaviour (23 library cases red until `cargo build -p pa-services --example serve` from the integration tree). Before any integration vitest run, rebuild the serve example right before it, or give every lane its own target dir.
- Đang dở: wave 1 lanes rs-runners (3.3, Sonnet), rs-supervisor (3.2 ompBridge, Opus). Carry into wave-1 briefs: ordered per-key queues are not counted in pending_bytes_cap (the first slice that wires with_ordered must cap concurrent keys); Node ignores processStartTime in rust-instance.lock (recycled pid blocks fail-closed, noted in 3.7); the TC-SLICE-03 race test for folder_state is probabilistic. Linux/macOS only on CI (branch not pushed). User checks: 1.4, 1.5, 2.R.
- Tiếp theo: wave 1 lanes per §12b, each from feat/rust-server after the 3.0b merge (rs-supervisor 3.1(b) -> 3.2, rs-runners 3.3, rs-library 3.4 -> 3.5a -> 3.5b). Each brief asks "is this object per folder / per Node generation / per socket?".

## Đã thử

| Cách                                                                        | Kết quả                                  | Vì sao / bằng chứng                                                                                                                 |
| --------------------------------------------------------------------------- | ---------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| Plan v1: Rust front door routing by message type                            | thất bại (review blocked)                | in-process coupling cli.ts:322-364, fan-out companySnapshotRequest, privilege tiers                                                 |
| Plan v2: async stubs only                                                   | thất bại (review blocked)                | sync getters/live objects need replicas; fixed in v3                                                                                |
| Running rustRpc/contract tests after a merge without rebuilding dist/cli.js | thất bại (1 false red)                   | tests run the prebuilt bundle; always `node esbuild.js` first                                                                       |
| Trusting a lane's "contract green through the host" claim                   | thất bại (P1 found in review)            | `cli.ts` always passed the bundled PTY helper, so the env swap never ran; ask lanes for process/log evidence the Rust side ran      |
| Usage contract fixture 1 h / 1 day before now                               | thất bại after midnight                  | both turns fell on one local day; fixed to local noon of two days (ea7918fc)                                                        |
| `void` calls through a stub                                                 | thất bại (review P2 in reaper and herdr) | Node members never rejected; stub rpc rejects on disconnect → unhandled rejection kills Node; catch in the stub                     |
| Auto-merging two lanes that both append to services.ts                      | xung đột xen kẽ                          | resolve as ours per hunk + append the other lane's whole block from stage :3                                                        |
| `npm run build:webview` in worktrees                                        | thất bại                                 | pre-existing tsc -b errors (BoardShell.tsx, CloudTerminal.tsx, transport/index.ts, cloudRows.test.ts); agents used `npx vite build` |

## Ràng buộc đang có

- User decisions D1–D5 (design §16): retire VS Code ext, no legacy pixel office/hooks port, Rust skills installed, worktrees allowed, early Tauri app with bundled Node. (nguồn: người dùng, "oke apply")
- Shared `CARGO_TARGET_DIR=V:/cargo-target/pixel-agents`; one heavy build at a time; set `PIXEL_AGENTS_BOARD_LOG` to a temp file when running the host in tests.
- Never log the board token or the RPC secret; argv-only spawns; core/src/messages.ts and pa-protocol messages.rs are generated only.
- No local Playwright; no push without the user; no worktree removal without "cho phép git xoá".
- Merged chain worktrees still on disk: rs-map, rs-proto, rs-contract, rs-fakes, rs-p1, rs-p1fix, rs-engine, rs-tauri, rs-tauri-fix.

## Ràng buộc thay đổi lần này

- Thêm: design §5.8 (lifecycle members are connection-scoped; per-member deadlines; voice via temp files; one authenticated RPC peer; HMAC proof from the host).
- Thêm: the desktop app trusts a running board only when the OS socket owner = server.json pid = reported pid (Windows only so far).
- Thêm (3.0b): Node exit code 78 = configuration refusal (Requires missing / slice not ported), never restarted by the host; the host passes PIXEL_AGENTS_RPC_GENERATION and PIXEL_AGENTS_RPC_HOST_PID, both stripped by takeRustRpcEnv before agent children spawn.

## Câu hỏi còn mở

- Non-Windows desktop: no socket-owner query yet, so the app never trusts even its own server on macOS/Linux. Needed before any macOS/Linux build is used.
- Push feat/rust-server to a remote so CI (rust, contract on 3 OS, domain-edges) runs? Needs the user's choice of remote (mine or private).
