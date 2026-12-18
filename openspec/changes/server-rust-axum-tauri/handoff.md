# Handoff: port Agent Board server to Rust (axum) + Tauri

<!-- Read before continuing the branch. Update before reporting done or ending a session. -->

Cập nhật: 2026-12-18 23:15 · bởi: claude (cc-04a211ee) · nhánh: feat/rust-server (worktree V:/pixel-agents.worktrees/rust-server, base = local main, never origin/main) · OpenSpec: server-rust-axum-tauri

## Mục tiêu

Port `server/` (Node/Fastify) to Rust step by step with the inverted strangler of design.md §5 (Rust host first, Node behind it, services move one by one behind TS stubs), then wrap it in a Tauri 2 app. React UI unchanged. See proposal.md.

## Trạng thái

- Xong (all merged --no-ff into feat/rust-server, nothing pushed):
  - P0: 0.1–0.6b done; 0.3 critic review folded into design §5.8. 0.7 deferred (only needed at P3; Playwright runs on cloud only).
  - P1: 1.1 pa-rpc, 1.2 TS rpc client/stubs, 1.3 pa-cli host, 1.6 RPC amendments + review fixes, 1.4 `board-start.ps1 -Engine host|node` (automated part), 1.5 Tauri shell + security fixes.
  - Evidence on the merged tree (2026-12-18): `cargo fmt --check` 0; `cargo clippy --workspace --all-targets --locked -D warnings` 0; `cargo test --workspace` 122 passed; `npm run test:server -- rustRpc.test.ts` 24 passed; `npm run test:contract` 82 passed / 2 skipped both against Node and with `PIXEL_AGENTS_BOARD_CMD=V:/cargo-target/pixel-agents/release/pixel-agents.exe`; `pwsh -File scripts/board-start.test.ps1` all passed; NSIS bundle `V:/cargo-target/pixel-agents/release/bundle/nsis/Agent Board_0.1.0_x64-setup.exe` (35.3 MiB) built by the fix agent.
- Đang dở: user checks for 1.4 (run the board through the host for a day) and 1.5 (TC-APP-01/02/04, see tasks.md 1.5 Done line). CI has never run: the branch is not pushed.
- Tiếp theo: P2 in the order of design §5.8.12: 2.8a folder picker → voice → usage, then 2.8b reaper, 2.3 herdr, 2.4 ledger; 2.1/2.2 PTY on its own chain (2.1 terminal spike first). Each service: conformance suite → Rust impl in a chain worktree → swap on feat/rust-server → reviewer (+security-reviewer for voice/herdr/PTY).

## Đã thử

| Cách                                                                        | Kết quả                   | Vì sao / bằng chứng                                                                                                                 |
| --------------------------------------------------------------------------- | ------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| Plan v1: Rust front door routing by message type                            | thất bại (review blocked) | in-process coupling cli.ts:322-364, fan-out companySnapshotRequest, privilege tiers                                                 |
| Plan v2: async stubs only                                                   | thất bại (review blocked) | sync getters/live objects need replicas; fixed in v3                                                                                |
| Running rustRpc/contract tests after a merge without rebuilding dist/cli.js | thất bại (1 false red)    | tests run the prebuilt bundle; always `node esbuild.js` first                                                                       |
| `npm run build:webview` in worktrees                                        | thất bại                  | pre-existing tsc -b errors (BoardShell.tsx, CloudTerminal.tsx, transport/index.ts, cloudRows.test.ts); agents used `npx vite build` |

## Ràng buộc đang có

- User decisions D1–D5 (design §16): retire VS Code ext, no legacy pixel office/hooks port, Rust skills installed, worktrees allowed, early Tauri app with bundled Node. (nguồn: người dùng, "oke apply")
- Shared `CARGO_TARGET_DIR=V:/cargo-target/pixel-agents`; one heavy build at a time; set `PIXEL_AGENTS_BOARD_LOG` to a temp file when running the host in tests.
- Never log the board token or the RPC secret; argv-only spawns; core/src/messages.ts and pa-protocol messages.rs are generated only.
- No local Playwright; no push without the user; no worktree removal without "cho phép git xoá".
- Merged chain worktrees still on disk: rs-map, rs-proto, rs-contract, rs-fakes, rs-p1, rs-p1fix, rs-engine, rs-tauri, rs-tauri-fix.

## Ràng buộc thay đổi lần này

- Thêm: design §5.8 (lifecycle members are connection-scoped; per-member deadlines; voice via temp files; one authenticated RPC peer; HMAC proof from the host).
- Thêm: the desktop app trusts a running board only when the OS socket owner = server.json pid = reported pid (Windows only so far).

## Câu hỏi còn mở

- Non-Windows desktop: no socket-owner query yet, so the app never trusts even its own server on macOS/Linux. Needed before any macOS/Linux build is used.
- Push feat/rust-server to a remote so CI (rust, contract on 3 OS, domain-edges) runs? Needs the user's choice of remote (mine or private).
