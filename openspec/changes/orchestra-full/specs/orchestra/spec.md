## ADDED Requirements

### Requirement: Features start on first use

The app SHALL start a feature's service only when a client first uses it.

#### Scenario: Idle app

- **WHEN** the app runs with idle conductors and no feature was opened
- **THEN** no feature service, poll or child process runs

### Requirement: Parallel jobs do not overwrite each other

Jobs that edit files at the same time SHALL each work in their own worktree, and the app SHALL show what each changed.

#### Scenario: Two jobs edit one repository

- **WHEN** two running jobs change files
- **THEN** each has its own folder and branch, and its panel lists only its own changes

### Requirement: Usage and accounts

The app SHALL show what is left for the accounts in use and SHALL let the user pick the engine and account of a conductor, without showing any secret value.

#### Scenario: Unknown usage

- **WHEN** usage cannot be read
- **THEN** the app says it is unknown and shows no made-up number

### Requirement: Work elsewhere is reachable

The app SHALL offer a terminal in the project's folder, sessions started outside the app, search over past work, and cloud machines.

#### Scenario: Send to a cloud machine

- **WHEN** a conductor's work would go to a cloud machine
- **THEN** the app asks once, naming the machine and the branch, before anything is sent

### Requirement: Read-only link

A shared link SHALL show one conductor and SHALL refuse every command.

#### Scenario: Command over a shared link

- **WHEN** a client of a shared link sends any command
- **THEN** it is refused and nothing changes
