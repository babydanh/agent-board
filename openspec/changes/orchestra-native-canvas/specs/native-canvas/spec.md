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
