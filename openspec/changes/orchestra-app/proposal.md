# Orchestra: one named conductor per project

## Why

The Board shows every session as its own thing: many sessions stay open, much text, heavy to read. The user wants a small desktop app where each project has ONE named conductor; the user talks to the conductor, and it splits work into subagents that live only while they work.

Approved by the user on 2026-12-22 ("apply") from the clickable prototype `.lavish/plan.html` (copied to `prototype.html` here).

## What changes

- New Rust crate `pa-orchestra`: conductors, their Claude Code process, jobs, questions, persistence.
- New lean server mode (static page + one WebSocket) in `pa-server`; no Node, no Board services.
- New page `webview-ui/orchestra.html`: Canvas, text Kanban, conversation and job log.
- The Tauri app serves this page in-process and no longer bundles Node.

## Decisions

- D1 Canvas is the main view of one conductor; "Tất cả" opens on Kanban. Both views everywhere.
- D2 It stops to ask only for merge, push/deploy and secrets, plus questions the conductor itself asks.
- D3 Claude Code first; omp later.
- D4 The old Board stays available, untouched, until the app has been used daily; removing it is a later change.

## Out of scope

omp engine, remote machines, phone layout beyond not breaking, removing the Board code.
