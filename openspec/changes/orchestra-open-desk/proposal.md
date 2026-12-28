# Orchestra: open desk, full trace, never locked

## Why

The owner runs many projects at once and is stopped by the app itself (seen on 2026-12-29):

- The Salesbot conductor shows "Đợi chỗ": two workers that wait for an answer hold the places of this computer, so the owner's own message to the conductor is not even read.
- Workers stop for harmless commands although the owner gave full rights.
- A tile shows "… +19 dòng": what a worker ran and what came back cannot be read in full.
- Questions sit in single tiles. Brainstorm questions written as plain text (A / B) and lavish pages are nowhere collected, so they are missed.
- Workers may be started without skills; removing a finished worker is hard to find.

## What changes

1. A conductor is always reachable: it needs no free place, and its message box is never locked.
2. Full rights are a switch of their own, on by default. Only what reaches others still asks.
3. Every command of every worker leaves a full, lasting trace that can be opened where it shows and in one list.
4. A desk of its own ("Bàn trả lời") queues every question, plan and lavish page of every project; one can ask back before answering.
5. Conductors and workers have all skills; brainstorming always comes back to the owner through the desk.
6. Resting workers stay as placeholders with their memory; done ones are removed with one press, with undo.

## Not in this change

No new engine, no new dependency, no change of how work is pushed to main, deployed or merged.
