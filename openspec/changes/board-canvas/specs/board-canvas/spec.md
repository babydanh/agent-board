# board-canvas

## ADDED Requirements

### Requirement: Every function of the Board has a place on the canvas page

The canvas page SHALL offer every function listed in `inventory.md`, on the Board's own stores and
server messages.

#### Scenario: A page of the Board

- **WHEN** the user presses an icon of the rail or picks a page in the palette
- **THEN** the page opens inside the canvas page's frame with the same actions as in the Board

#### Scenario: A session

- **WHEN** the user presses a face
- **THEN** the full panel of that session opens at the side, and right click shows its full menu

### Requirement: The canvas shows real sessions with the Board's faces

The canvas SHALL draw every project as a group and every session of it as its `SessionFace` with name,
state, model and last line, joined by lines to its subagents and squad members.

#### Scenario: Sixty sessions in twelve projects

- **WHEN** 60 sessions in 12 projects are shown
- **THEN** no two boxes overlap and sessions that rest are folded into a row of small faces

#### Scenario: An agent waits for the user

- **WHEN** a session asks a question
- **THEN** its face is in sight, says so in words, and is counted in the header

#### Scenario: Coming back

- **WHEN** the page is loaded again
- **THEN** the position, the zoom, the view and the unfolded groups are as the user left them

### Requirement: The canvas can be used without a pointer and without motion

Every face, card and button SHALL be reachable by keyboard with a name that a screen reader says, and
nothing SHALL move by itself when the system asks for reduced motion.

#### Scenario: Keyboard

- **WHEN** the user tabs to a face and presses Enter, or Shift+F10
- **THEN** its panel, or its menu, opens

### Requirement: The desktop app uses one Board per home

The app SHALL use the Board that already runs for the user's home and SHALL start its own engine only
when none runs. It SHALL NOT end the Board's agents without asking.

#### Scenario: A Board already runs

- **WHEN** the app starts while a Board answers for the home
- **THEN** its projects and sessions are shown and no second Board is started

#### Scenario: Quitting

- **WHEN** the user quits the app and the app had started the Board
- **THEN** the user chooses whether the agents go on
