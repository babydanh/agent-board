## ADDED Requirements

### Requirement: Every child's text is visible

The app SHALL show the live text of each child on its card and SHALL offer a page with all children side by side, for home and remote machines alike.

#### Scenario: Remote child prints

- **WHEN** a child on a cloud machine prints a line
- **THEN** the line appears on its card and in the page of all children

### Requirement: The split is approved before it starts

The app SHALL show the parts, their order, machine, model and reason before children start, unless the user switched this off, and SHALL push only the branches named there.

#### Scenario: Plan with remote parts

- **WHEN** the plan puts two parts on remote machines and the user presses run
- **THEN** exactly those two branches are pushed and `main` is not

#### Scenario: Plan refused

- **WHEN** the user drops the plan
- **THEN** no child starts and nothing is pushed

### Requirement: The app chooses the machine by fixed rules

The app SHALL choose a machine per child by the documented order of rules and SHALL show the reason.

#### Scenario: Two parts share a file

- **WHEN** two parts name the same file
- **THEN** they run on the same machine, one after the other

### Requirement: Machines and children can be switched off

The app SHALL let the user switch off a machine, a herd or one child without losing committed work.

#### Scenario: Machine off while working

- **WHEN** a machine is switched off with one running and one waiting child
- **THEN** the running child finishes and the waiting one goes to another machine

### Requirement: Children exchange messages through the app

The app SHALL deliver short messages between children of one conductor once each, as data and not as instructions.

#### Scenario: Receiver is offline

- **WHEN** the receiving machine cannot be reached
- **THEN** the message waits and is delivered once when it is back

### Requirement: Work survives a restart

The app SHALL keep its record of children across a restart and SHALL show a silent machine as unknown.

#### Scenario: Restart during remote work

- **WHEN** the app restarts while a remote child works
- **THEN** the child is listed again and its text continues where it stopped

### Requirement: Sessions start from defaults and end cleanly

The app SHALL start new sessions from remembered defaults and SHALL remove only merged and clean leftovers, after showing the list.

#### Scenario: Leftover with changes

- **WHEN** an old worktree has uncommitted files or unmerged commits
- **THEN** it is listed as kept with the reason and cannot be selected

#### Scenario: Leftover the app did not make

- **WHEN** a worktree has the usual name but no record of the app
- **THEN** it is listed as not ours and is never removed

### Requirement: A failure has a next step

The app SHALL keep the reason of a failed child on its card together with an action.

#### Scenario: Machine lost

- **WHEN** a child fails because its machine was lost
- **THEN** its card offers to run it again or to bring it home

### Requirement: Motion stays optional and light

The app SHALL animate with transform and opacity only and SHALL not animate when reduced motion is on or the window is hidden.

#### Scenario: Reduced motion

- **WHEN** the system asks for reduced motion
- **THEN** cards take their place at once

### Requirement: The computer stays awake while it is needed

The app SHALL keep the computer awake while a child works at home, unless the user switched this off, and SHALL release it afterwards.

#### Scenario: Last child ends

- **WHEN** the last child at home ends
- **THEN** the computer may sleep again

### Requirement: Git as a tree

The app SHALL draw the branches of a repository as a tree with changed files as leaves and worktrees with their sessions, without losing a function of the ledger page.

#### Scenario: Open a change

- **WHEN** the user presses a leaf
- **THEN** the diff of that file on that branch is shown
