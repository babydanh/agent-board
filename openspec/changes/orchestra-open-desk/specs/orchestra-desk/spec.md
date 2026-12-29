## ADDED Requirements

### Requirement: A conductor is always reachable

The app SHALL start or reach a conductor for the user's message without waiting for a free place, and SHALL keep its message box usable in every state.

#### Scenario: Workers wait for answers

- **WHEN** every place is held by workers and the user writes to their conductor
- **THEN** the conductor's program starts at once and answers

#### Scenario: A worker waits for the user

- **WHEN** a worker waits for an answer
- **THEN** it holds no place and another worker may start

#### Scenario: Words while a turn runs

- **WHEN** the user writes to a conductor in the middle of a turn or with a question open
- **THEN** the message is accepted, shown as received and answered, and the question stays open

### Requirement: Full rights ask only for what reaches others

With full rights on, the app SHALL let every command run except a push to a shared or unnamed branch, a merge on the forge, a deploy, a publication and the reading of secret files, and SHALL refuse what destroys work.

#### Scenario: A read that names deploy

- **WHEN** a worker lists the runs of a workflow called deploy.yml
- **THEN** it runs without a question

#### Scenario: A settings file from before

- **WHEN** the settings hold no word about full rights
- **THEN** they are on

### Requirement: Every command leaves a full trace

The app SHALL keep every command a conductor or worker ran with time, exit code, duration and output, masked, and SHALL show it in full on demand, also after a restart and after the worker went to sleep.

#### Scenario: Lines left out in a tile

- **WHEN** the user presses "+19 dòng"
- **THEN** the whole output opens in place

#### Scenario: One list

- **WHEN** the user opens the trace of a project
- **THEN** all commands of all its workers stand in order of time, and can be narrowed by worker, by words and to those that failed

### Requirement: One desk for everything that waits for the user

The app SHALL collect every question, permission, plan, written choice and lavish page of every project in one queue of its own, kept over a restart, and SHALL let the user answer, ask back or put off each one alone.

#### Scenario: Several wait

- **WHEN** three projects ask at once
- **THEN** all three stand in the queue, and answering one sends only that answer and shows the next

#### Scenario: Asking back

- **WHEN** the user asks back about a question
- **THEN** the asker answers, and the question stays until it is answered or asked anew

#### Scenario: A page to look at

- **WHEN** a worker writes a lavish page and names it
- **THEN** it shows on the desk with its question, no window opens, and the page can reach neither the app nor the network

### Requirement: Skills and brainstorming

Conductors and workers SHALL have the user's skills, and an open decision SHALL come to the desk as a question with choices.

#### Scenario: An open request

- **WHEN** the user asks for something with more than one sensible way
- **THEN** a question with two or three choices reaches the desk before that part is built

### Requirement: Workers are kept and removed plainly

A resting worker SHALL stay as a placeholder with its memory, SHALL be removable from its own tile with a chance to undo, and SHALL go by itself once it was done, merged and clean for an hour, leaving its notes to the next worker of its name.

#### Scenario: Done for an hour

- **WHEN** a worker was done, merged and clean at every look for an hour
- **THEN** it leaves the canvas, its files and branch stay, and a worker hired later under its name starts with its notes

#### Scenario: Failed work

- **WHEN** a worker failed or its commits are not merged
- **THEN** it stays until the user presses "Xoá", and its job can be taken from the list by itself

#### Scenario: Removal undone

- **WHEN** the user removes a worker and presses "Hoàn tác" within ten seconds
- **THEN** it is there as before, with its session and place on the canvas

#### Scenario: Tidying

- **WHEN** the user presses "Dọn thợ đã xong"
- **THEN** only workers that are done, merged and clean go, and the others are listed with the reason
