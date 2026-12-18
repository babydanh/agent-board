# Spec Delta

## Purpose

Run the board backend as a Rust binary (and later inside a Tauri desktop app) that the existing webview, hook script, `board` CLI, relay and fleet tools cannot tell apart from the Node server, while the migration keeps the board usable at every step.

## ADDED Requirements

### Requirement: Drop-in command line and files

The Rust `pixel-agents` binary SHALL accept the same flags as `server/src/cli.ts` (`--port`, `--host`, `--workspace`, `--allowed-host`, `--rotate-token`, `--no-terminal`, `--no-browser-reaper`, `--hide-token`, `--help`), SHALL print the same ready line, and SHALL read and write `~/.pixel-agents/standalone-token`, `server.json` and `servers/<pid>-<port>.json` with the same fields, permissions and atomic writes.

#### Scenario: Hook script and board CLI find the Rust server

- **WHEN** the Rust binary is running and `dist/hooks/claude-hook.js` or the `board` CLI starts
- **THEN** they discover its port and token from the same files and their requests are accepted

#### Scenario: Invalid port

- **WHEN** the binary is started with `--port abc`
- **THEN** it exits with code 1 and prints `Invalid --port`

### Requirement: Protocol parity with the AsyncAPI contract

Every frame the Rust front door sends on `/ws` MUST validate against `core/asyncapi.yaml`, and for every recorded golden scenario it MUST produce the same replies per request id as the Node server, after normalizing ids, timestamps, ports and paths; periodic broadcasts are compared only where a scenario waits for them.

#### Scenario: Snapshot request after a service moved

- **WHEN** a client sends `companySnapshotRequest` after the herdr link moved to Rust
- **THEN** the herdr roster, reaper status, workspace list and company snapshot in the replies equal the Node-only replies

#### Scenario: Golden replay

- **WHEN** the contract suite replays a golden transcript against the Rust binary
- **THEN** the normalized server messages equal the recorded ones

### Requirement: Authentication parity

The Rust server MUST apply the same handshake verdicts as `server/src/wsAuth.ts` (bad token, untrusted host, privileged), the same Origin rules and close codes, constant-time token comparison, read-only handling for unprivileged sockets, and MUST NOT write the token or a `token=` query value to any log.

#### Scenario: Wrong token in standalone mode

- **WHEN** a socket connects to `/ws` with a wrong token from an allowed origin
- **THEN** it stays connected read-only, only `webviewReady` is accepted, and every other command gets the same correlated refusal or settings re-send the Node server gives, so no UI request is left without an answer

#### Scenario: Foreign origin

- **WHEN** a socket connects to `/ws` with an Origin whose host differs from the Host header
- **THEN** it is closed with the forbidden-origin close code and no message is processed

### Requirement: One owner per service during migration

Until the final flip, the Node server SHALL keep serving the browser, and each service listed as ported SHALL run only in the Rust host and be reached by Node through an RPC stub with the same interface; the Node implementation of a ported service MUST NOT be constructed, and removing the service from the list MUST restore the Node implementation without data migration.

#### Scenario: Ported service

- **WHEN** the herdr link is listed as ported and the board starts
- **THEN** only the Rust host connects to herdr, the company runtime's work items still prompt and read agents through the stub, and the Node herdr class is never constructed

#### Scenario: Rollback

- **WHEN** a service is removed from the ported list and the board restarts
- **THEN** the Node implementation runs again on the same files and the board behaves as before

#### Scenario: RPC connection lost

- **WHEN** the RPC pipe breaks during a call
- **THEN** the call fails with a typed error that the board shows, and the host restarts the service; no call is silently dropped

### Requirement: Terminal snapshots replay to the same screen

A terminal snapshot produced by the Rust server, written into a fresh xterm.js terminal, MUST reproduce the characters and cursor position of the screen that the Node server's snapshot reproduces for the same PTY output, and terminal sequence numbers MUST stay monotonic per session and run epoch.

#### Scenario: Late attach to a running Claude session

- **WHEN** a browser attaches to a terminal that has been running a TUI for a while
- **THEN** after the snapshot it shows the same screen as the Node server would, and live frames continue from the snapshot sequence without gaps or repeats

### Requirement: Safe process handling

The Rust server SHALL start external programs only with argument arrays and never through a shell, SHALL keep child processes in an OS-level group that is torn down when the server exits on Windows, and SHALL never write to the omp-owned SQLite databases.

#### Scenario: Board crashes

- **WHEN** the Rust server process is killed on Windows
- **THEN** the PTY and agent processes it supervised in its job group are terminated, and processes it did not start are untouched

### Requirement: Desktop app

The Tauri app SHALL host the same server in-process, open the board in its own window on the loopback URL, allow only one running instance, keep running in the tray when the window is closed, and SHALL work with the unchanged webview build.

#### Scenario: Second launch

- **WHEN** the user starts the app while it is already running
- **THEN** the existing window is focused and no second server starts
