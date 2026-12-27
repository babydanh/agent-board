# Orchestra on a native canvas (Templum)

> 2026-12-27: the user stopped the fork as an app. The work goes on in the Orchestra window (Tauri), whose canvas
> now looks and moves like Templum's (group 6 of the tasks). What was added to the engine for 4.3 to 4.9 stays.

## Why

The page inside the Tauri app costs too much: with the window open the app used 40-98% of a core and about
520 MB. The user wants smooth dragging, live terminals on the canvas, flat faces, and things that can be hidden
to stay light. Templum (Rust, GPUI, MIT) already has the canvas and the terminals.

## What Changes

- **Base**: a fork of Templum v0.2.0 (branch `orchestra`) becomes the window; the Orchestra engine keeps the
  splitting, cloud, memory and questions.
- **Light**: output of terminals nobody types in redraws at most 10 times a second.
- **Hide**: a block or a whole project folds into its face; it keeps running, draws nothing new, and still
  shows when it needs the user. A minimised window stops the work that only serves the screen.
- **Faces and frames**: Tổng, project frames and faces as in the approved mock-up.
- **Engine**: hand over work, plan, answers, workers and +/- come from the engine; cloud workers get live blocks.

## Impact

- New repository checkout `templum-orchestra`; this repository's engine gains only what the window asks for.
- The Tauri window stays usable, on the same engine, until every feature is moved.
