# Tasks

Base: `feat/orchestra`. Each lane has its own machine and worktree; files do not overlap.

## 1. Xưởng and canvas (danh3, `cloud/danh3-xuong`)

Files: `webview-ui/src/company/canvas/**`, `webview-ui/test/**`, `webview-ui/src/index.css` only for a missing token. In: `mockup.html`, the wire types in `core/src/orchestra.ts`. Out: commits on the branch.

- [ ] 1.1 TC-FACTORY-01..: a model that sorts parts into stages, joins every open question, leaves out replaced work. Check: `npx vitest run test/factoryModel.test.ts`
- [ ] 1.2 The view "Xưởng", first by default (old saved choices move over once), with the drawer. Check: `npx vitest run test/factoryView.test.ts`
- [ ] 1.3 TC-WIRE-: wires apart, workers under their lead, workers at rest folded. Check: `npx vitest run test/boardCanvasWires.test.ts test/boardCanvasTiles.test.ts`
- [ ] 1.4 Whole: `npx tsc --noEmit`, `npx vitest run`, `npx eslint src test`, build; shots at 375, 768, 1440

## 2. Machines (danh4, `cloud/danh4-nen`)

Files: `rust/crates/pa-server/src/orchestra/machines/**`, `rust/crates/pa-orchestra/src/service/**`. Out: commits on the branch.

- [x] 2.1 TC-CLOUD-02: a part takes along the commits of what it follows. Check: `cargo test -p pa-server --lib machines::`
- [x] 2.2 TC-CLOUD-03: a part whose session rests unfinished is shown as asking. Check: the same
- [x] 2.3 Whole: fmt, tests of three packages, clippy `-D warnings`

## 3. News, notes, packaging (this computer)

Files: `rust/apps/desktop/src-tauri/src/{waiting,server}.rs`, `rust/crates/pa-orchestra/src/conductor/**`.

- [ ] 3.1 TC-NEWS-01, 02: what is over is told, a question left for two minutes is told again. Check: `cargo test waiting` in `src-tauri`
- [x] 3.2 TC-CLEAR-01, 02: notes and a new session instead of compacting. Check: `cargo test -p pa-orchestra --lib mid_work`
- [ ] 3.3 Merge 1 and 2, check once, package, tell the user, install
