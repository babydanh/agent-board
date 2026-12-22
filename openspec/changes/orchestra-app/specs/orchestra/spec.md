## ADDED Requirements

### Requirement: Named conductor per project

The app SHALL let the user create, rename and remove a conductor bound to one project folder, and SHALL keep no Claude process for an idle conductor.

#### Scenario: Idle conductor

- **WHEN** a conductor's turn has ended, no subagent runs and no question is open for 60 seconds
- **THEN** its Claude process has exited and the next message resumes the same conversation

### Requirement: Jobs mirror real subagents

The app SHALL show each subagent as a job with its state, latest lines and order, on Canvas and Kanban.

#### Scenario: Parallel subagents

- **WHEN** the conductor starts two subagents at once
- **THEN** both show as running at the same depth, and each turns done when Claude reports it finished

### Requirement: Questions are answered in place

The app SHALL show a question or permission request with its options and SHALL send the user's choice back to the same process once.

#### Scenario: Push asks first

- **WHEN** the conductor or a subagent wants to run `git push`
- **THEN** the command has not run, a yellow question shows, and it runs only after the user allows it

#### Scenario: Double click

- **WHEN** the same question is answered twice
- **THEN** only the first answer is sent

### Requirement: Conversation and job log

The app SHALL show the conversation of a conductor and the text log of a job in the side panel.

#### Scenario: Open a job

- **WHEN** the user opens a running job
- **THEN** its kept lines show and new lines are appended as they arrive

### Requirement: Local only

The server SHALL bind to loopback and SHALL refuse a socket without the token or from another origin.

#### Scenario: Foreign origin

- **WHEN** a page of another origin opens the socket
- **THEN** the handshake is refused
