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

### Requirement: The tile of a conductor is the conductor

The tile of a conductor SHALL be one terminal: the talk with it, and a prompt below it. What is typed there SHALL go to the conductor, and a press anywhere in the tile SHALL lead to the prompt. The tile SHALL offer no shell of its own; the shell of the project's folder SHALL be in the panel beside the canvas.

#### Scenario: Giving the first work

- **WHEN** nobody has talked to a conductor yet
- **THEN** its tile says where to give it work and no shell runs

#### Scenario: Typing on the canvas

- **WHEN** the user presses the black ground of a conductor's tile, types and presses Enter
- **THEN** the words stand in the talk and the conductor gets them

### Requirement: The tile of a conductor shows what it does

Between the words the tile SHALL show the conductor's own tool calls and the first lines of what came back, that it is at work, and how full its conversation is. A shared link SHALL NOT show the calls or their output.

#### Scenario: Looking into a repository

- **WHEN** a conductor runs a command before it answers
- **THEN** the command and the first lines of its output stand between the question and the answer

### Requirement: The panel tells what goes on

The panel of a conductor on the canvas SHALL open with those below it and what each does now, its own jobs, a plan that waits and its last words, and SHALL offer the whole talk beside it. The panel of the head SHALL be open from the start on a wide window until the user closes it. Inside a project's frame, the tile of its conductor SHALL NOT repeat the face and the name of the frame.

#### Scenario: A project at work

- **WHEN** the user opens the panel of the head while a project works
- **THEN** the project stands there with the job it does, and a press opens it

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

### Requirement: The tile one types in is Claude Code itself

The tile of the head or of a project below it that the user works in SHALL show the conductor's own
Claude Code in a terminal, on the same conversation as the drawn talk. Every other tile SHALL be
drawn. What is typed there and what the app hands over SHALL both be turns of that one conversation.

#### Scenario: Going to another tile

- **WHEN** the user presses another conductor's tile
- **THEN** the tile left behind is drawn again with the whole talk, its Claude Code finishes its turn
  and leaves once it has rested, and the next opening goes on with the same conversation

#### Scenario: Work given in the terminal

- **WHEN** the head prints a plan in its terminal and the user presses run
- **THEN** the project's workers do the parts, and what they report is typed into that terminal and
  summed up there

#### Scenario: A question nobody sees

- **WHEN** Claude Code asks for a permission in its terminal while the user looks at another tile
- **THEN** the drawn tile says that it waits, and the app types nothing until it is answered

#### Scenario: A conductor with subagents of its own

- **WHEN** a conductor stands below no head
- **THEN** it keeps the drawn talk, for the app cannot follow subagents started in a terminal

### Requirement: A terminal opened outside moves in with its talk

The window SHALL list the Claude Code sessions open in terminals outside the app and move the chosen
ones in: the program there is ended, and its conversation goes on in the blank conductor of its
folder, else in a conductor of its own. A session SHALL never run in both places.

#### Scenario: The session is at work

- **WHEN** a chosen session is in a turn or asks the user something
- **THEN** it is left alone, and moved in once it rests while the window stays open

#### Scenario: A command it started still runs

- **WHEN** a session rests but a command of it runs
- **THEN** it is not chosen for the user, and moved only when the user chose it, told that the command stops
