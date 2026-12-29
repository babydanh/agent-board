## ADDED Requirements

### Requirement: The first view tells where all work stands

The app SHALL open on a view that shows every open question in words, and for each project its parts by stage.

#### Scenario: A question waits

- **WHEN** a conductor or a part asks the user something
- **THEN** its words, who asks and what waits for the answer stand at the top, with a button to answer

#### Scenario: A part is opened

- **WHEN** the user presses a part
- **THEN** a drawer shows its task, steps, files, branch, machine, check, changes, proofs, why it waits or failed, and its last words

#### Scenario: Work that was replaced

- **WHEN** a part was stopped or failed and a later part took its place
- **THEN** it is not counted as failed

### Requirement: Wires on the canvas can be followed

The canvas SHALL keep the wires of different orchestras apart and place each worker under the one that leads it.

#### Scenario: Two projects with several workers

- **WHEN** both are drawn
- **THEN** no two wires of different leads share a stretch, and no wire crosses a tile it does not belong to

### Requirement: Work on a machine does not stop in silence

The app SHALL send the commits a part builds on, and SHALL tell the user when a part on a machine ended its turn without finishing.

#### Scenario: The base is on another worker's branch

- **WHEN** a part follows one whose commits are only on this computer
- **THEN** the branch pushed for it holds those commits, and the preview counts them

#### Scenario: The session on the machine rests

- **WHEN** it ended its turn, did not report done, and nothing of it runs
- **THEN** the part is shown as waiting for an answer with its last words, not as running
