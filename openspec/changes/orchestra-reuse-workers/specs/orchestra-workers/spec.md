## ADDED Requirements

### Requirement: Workers are not limited by number

The app SHALL NOT refuse or hold back work because of how many workers there are; only the load and the free memory of the computer, a limit the user set, heavy work and a shared folder or files MAY hold it back.

#### Scenario: Many workers have work

- **WHEN** 15 workers of a project have work, the limit is 0 and the computer is easy
- **THEN** a part for a new name gets a worker, and no part fails for want of one

#### Scenario: A queue on an easy computer

- **WHEN** six workers wait and the limit is 0
- **THEN** they start one after the other with time to measure the load between, and none starts while the computer is full

### Requirement: A worker at rest is used again

The app SHALL give a part to a free worker of the same name family before it makes a new one.

#### Scenario: The named worker is busy

- **WHEN** "Web" is busy, "Web 2" is free and clean, and the new part touches other files
- **THEN** "Web 2" gets it; with "Web 2" busy too, "Web 3" does

#### Scenario: Work of its own is not merged

- **WHEN** the copy of a free worker holds commits that are not merged, or files not committed
- **THEN** nothing of it is reset or removed, and the part goes to another worker

### Requirement: A worker says what it is for

The app SHALL show the conductor and the user a label for each worker, and whether it is free.

#### Scenario: The conductor plans

- **WHEN** the conductor reads its work, or starts a new session
- **THEN** each worker stands there with its label, its last part and one of: free, at work, waits for the user, holds work not merged

### Requirement: A worker starts other work clean

The app SHALL open a new session, with the notes of the old one, before a worker at rest takes work that does not go on from its last.

#### Scenario: Other work

- **WHEN** a free worker with a used session gets a part that neither follows nor replaces its last one
- **THEN** its notes are written first, the part starts in a new session with them, and its clean and merged copy stands on the present code

#### Scenario: The same work goes on

- **WHEN** the part follows or replaces its last one and the session is not full
- **THEN** the session is kept

### Requirement: The same part does not run twice

A new part with the title or the task of a part that is open, and without "replaces", SHALL NOT start while the old one is open, here or on another machine.

#### Scenario: The old part runs

- **WHEN** the project gives the title of a part that runs again, for this computer or for a machine
- **THEN** the new part waits, says "trùng với phần <id> đang mở", and the conductor is told at once so that it picks one

#### Scenario: The old part has not started

- **WHEN** the old part still waits
- **THEN** the new part takes its place, and what followed the old one follows the new one

#### Scenario: One of the two is dropped

- **WHEN** the conductor drops the new part while the old one is open
- **THEN** what followed the new one follows the old one, and none of it fails or stays stuck

#### Scenario: Meant so

- **WHEN** the conductor prints the same plan again after it was told
- **THEN** both run
