## ADDED Requirements

### Requirement: Background terminals redraw at a bounded rate

The window SHALL redraw for the output of terminals that do not have the keyboard at most 10 times a second,
and SHALL draw the output of the focused terminal without that delay.

#### Scenario: Several agents write at once

- **WHEN** five visible terminals without the keyboard write continuously
- **THEN** their output causes at most 10 redraws a second, and their last output is on screen when they stop

### Requirement: Hidden blocks cost no drawing

The user SHALL be able to hide a block or all blocks of a project. A hidden terminal SHALL keep running, SHALL
NOT cause redraws with its output, and SHALL still show that it needs the user or has finished.

#### Scenario: A hidden agent asks something

- **WHEN** a hidden agent starts waiting for an answer
- **THEN** its face shows it, and opening the face brings the terminal back at its old place and size

### Requirement: A minimised window rests

While the window is minimised, work that only serves the screen SHALL stop, and SHALL resume when the window
is shown again. Terminals and the reporting of agents that need the user SHALL continue.

#### Scenario: Minimise and return

- **WHEN** the window is minimised and later shown
- **THEN** no cursor blink, theme or file look ran meanwhile, and the canvas is up to date once shown

### Requirement: A correction holds from the next session on

The engine SHALL turn a correction of the user into a proposed rule or skill, and SHALL write it into the project
only when the user agrees.

#### Scenario: The user agrees to a habit

- **WHEN** the user keeps the proposed habit
- **THEN** its file is in the project's `.claude` folder and the next new session follows it

### Requirement: Repeated work asks a model only when a script found something

A routine SHALL be woken by a new commit or at most once an hour, SHALL run its script first, and SHALL run alone
only after a clean run by hand.

#### Scenario: A day without events

- **WHEN** a routine looks for a whole day and its script prints nothing
- **THEN** no model is asked

#### Scenario: A run fails

- **WHEN** a routine that runs alone fails
- **THEN** it stops running alone until it has run clean by hand again

### Requirement: A tile holds a real shell

The tile of a conductor SHALL show a running shell of its project's folder that is typed in on the canvas, and SHALL offer the talk with the conductor beside it.

#### Scenario: Typing a command on the canvas

- **WHEN** the user presses the tile of an idle conductor and types a command
- **THEN** the command runs in the folder of that project and its output shows in the tile

### Requirement: The tile of a job opens a shell where the job works

The tile of a job SHALL show its log until the user asks for the shell. The shell SHALL open in the worktree of the job, on the cloud machine for a job that runs there, and SHALL NOT open in the project's folder when that worktree is gone.

#### Scenario: Looking into the work of a job

- **WHEN** the user chooses cmd in the tile of a job and types a command
- **THEN** the command runs in the worktree of that job and its output shows in the tile

#### Scenario: The worktree is gone

- **WHEN** the user chooses cmd for a job whose worktree was removed
- **THEN** the tile says so and no shell starts

### Requirement: A tile is held anywhere

A tile that is not typed in SHALL be dragged by any part of it at every zoom, a frame by its ground, and a tile moved before SHALL stay where it was put.

#### Scenario: Dragging two tiles in turn

- **WHEN** the user drags one tile by its text and then another
- **THEN** each follows the pointer and the first one stays where it was left
