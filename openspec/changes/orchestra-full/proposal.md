# Orchestra: every Board feature, in the new interface

## Why

Orchestra (change `orchestra-app`) replaces how work is given and followed, but terminals, usage, history, cloud machines, omp and the rest exist only in the old Board. The user asked on 2026-12-23 for all of them in the new interface, built with help of the cloud machines.

## What changes

Each old feature gets a small place in Orchestra, or a stated reason why it is no longer needed. The page stays compact: little text, no new main screens. A service starts only when its feature is used, so an idle app stays small.

| Id  | Feature                                                                                       | Place in the page                                   |
| --- | --------------------------------------------------------------------------------------------- | --------------------------------------------------- |
| F1  | Own worktree for each parallel job; changes of a job (files, diff)                            | Job panel, tab "Thay đổi"                           |
| F2  | Usage: what is left per account                                                               | One line in the title bar; details on press         |
| F3  | Conductor on omp as well as Claude Code                                                       | Choice in the create form                           |
| F4  | Account per conductor                                                                         | Choice in the create form and the conductor's panel |
| F5  | Terminal in the project's folder                                                              | Tab in the conductor's panel, loaded on first use   |
| F6  | Sessions started elsewhere (terminal, herdr): list, read, take over                           | "Phiên khác" in the all view                        |
| F7  | History: search past jobs and conversations, and the activity ledger                          | Search (Ctrl K)                                     |
| F8  | Cloud machines: state, and giving a conductor's work to one                                   | Choice in the create form; state on press           |
| F9  | Library: skills and prompts                                                                   | "/" in the message box                              |
| F10 | Voice                                                                                         | Microphone in the message box                       |
| F11 | Read-only link to one conductor                                                               | Conductor's panel                                   |
| F12 | Desktop: folder picker, notification when a question waits, start with Windows, pasted images | Where they belong                                   |

Not carried over: work cards, squads, the pixel office (jobs replace them); this is written in the page's help, not silently dropped.

## Out of scope

Deleting the Board's code; phones as a main target.
