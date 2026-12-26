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

#### Scenario: A branch grown from another branch

- **WHEN** a branch left a branch other than the base
- **THEN** its limb carries only the files it changed since it left that branch, and its diffs are read against it

### Requirement: The canvas is a workflow

The canvas SHALL draw each project from left to right: the project, its conductor, the children grouped by machine, a child that waits for another right of it, and one node where every branch is checked and merged. Projects SHALL stand under each other.

#### Scenario: Children on two machines

- **WHEN** a conductor has children at home and on a cloud machine
- **THEN** each machine has its own frame with its name, how many run of how many, and a switch, and wires run from the conductor to each child and from the children to the merge node

#### Scenario: A child that waits for another

- **WHEN** a child follows another child
- **THEN** it stands right of that child, joined to it by a dashed wire while it waits

### Requirement: A card says what its child does and what can be done

A child's card SHALL show its face, name, work, progress, newest two lines, model and branch, and the buttons its state allows. The page SHALL NOT show the engine's refusal text on a stopped card.

#### Scenario: Waiting child

- **WHEN** a child waits for another
- **THEN** its card is faded and names the child it waits for

#### Scenario: Stopped child

- **WHEN** a stopped child's last line is the engine's refusal of a tool
- **THEN** the card does not show that line

### Requirement: Machines and projects are always in reach

The canvas SHALL show a side panel with the projects and the machines, and SHALL place every new part by the chosen mode: the app's own rules, only this computer, or only a cloud machine.

#### Scenario: Only this computer

- **WHEN** the mode is "Máy nhà" and a plan is shown
- **THEN** no part is placed on another machine

### Requirement: The plan can be trimmed before it starts

The plan panel SHALL let the user drop one part, choose its machine and its model, and SHALL name how many children the press starts.

#### Scenario: A part is dropped

- **WHEN** the user drops one part and presses run
- **THEN** that child does not start and nothing is pushed for it

### Requirement: No branch leaves without having been listed

The app SHALL push only a branch that was listed at a press of the user. A branch that was not listed SHALL be asked about first, and a plan that waits for its press SHALL be kept over a restart of the app.

#### Scenario: A waiting part moves

- **WHEN** a waiting part moves to another machine whose branch was not listed
- **THEN** nothing is pushed for it until the user agrees to that branch

#### Scenario: A part is revived

- **WHEN** a stopped or failed part is run again on a new "-r" branch
- **THEN** nothing is pushed for it until the user agrees to that branch

#### Scenario: Restart with a plan waiting

- **WHEN** the app restarts while a plan waits for its press
- **THEN** the plan is shown again and nothing has been pushed

### Requirement: Motion tells what happened

The canvas SHALL show a change of state by motion: children leaving their conductor, a package flying to a machine, branches flowing into the merge node and messages flying between cards.

#### Scenario: A part leaves for a cloud machine

- **WHEN** a waiting child on a cloud machine starts
- **THEN** a package flies from the conductor to its card, unless reduced motion is on or the window is hidden

#### Scenario: A page left open

- **WHEN** nothing new happens
- **THEN** no effect runs on the canvas at all, whatever is at work

#### Scenario: Much happens at once

- **WHEN** more than six things would move at the same moment
- **THEN** six move and the rest are shown where they end

#### Scenario: A big canvas

- **WHEN** there are more than twenty cards
- **THEN** finished children are only dots and cards far outside the window are not drawn

#### Scenario: A window nobody can see

- **WHEN** the window is hidden or minimized
- **THEN** nothing moves and the page asks the engine nothing on a timer

### Requirement: The canvas shows where work really happens

The canvas SHALL draw the sessions of each repository under a Project's folders as a group of their own, a linked worktree with its origin. Until the user moves it, a first picture too tall for the window SHALL start at its top.

#### Scenario: A project holding many repositories

- **WHEN** one Project's folder holds sessions of several repositories
- **THEN** each repository has its own group, and the first of them is in sight

### Requirement: A machine works on no more parts than its limit

The app SHALL let no more children work on this computer than its limit, over all conductors, also after a press that listed more. A part that finds no place SHALL wait, say so on its card, and be started when a place is free. The load shown for a machine SHALL count parts that share one session once.

#### Scenario: A press lists more parts than there are places

- **WHEN** the user presses run for more parts on this computer than it has places
- **THEN** only as many children start as there are places and the others show "Đợi chỗ trên máy này"

#### Scenario: A place becomes free

- **WHEN** a child of this computer ends while a part waits for a place
- **THEN** its conductor is told once to start that part

### Requirement: No child outlives the app

A conductor's program SHALL end when the app ends, also when the app is killed. On Linux the system is asked to signal it; on Windows the job that holds its process tree closes with the app (not checked here). macOS offers no such request: there a child ends when the app is stopped normally, and may outlive a forced kill.

#### Scenario: The app is killed

- **WHEN** the app receives SIGTERM or SIGKILL on Linux
- **THEN** no child it started is left running

### Requirement: Children are shown by name

The page SHALL show each child under an animal name fixed by its ids, with its task's title as the second line. The name is for display only: ids, titles, messages and branches are unchanged.

#### Scenario: Two parts with the same words

- **WHEN** a child's title says all there is to say of its task
- **THEN** its card shows its name and, below, the title once

### Requirement: Finished work folds away

A conductor whose children are all done SHALL keep its own card and fold the children into the row of small faces of its project.

#### Scenario: The last child finishes

- **WHEN** a conductor rests and every child is done
- **THEN** its children show as small faces under the project, and come back when the row is opened or one is chosen

### Requirement: A conductor with nothing to do here sleeps

A conductor whose program has nothing to do on this computer SHALL close it and show that it sleeps. Reading what it said SHALL NOT start it; a message or new work SHALL resume the same conversation. It SHALL NOT sleep while a child here runs, a background command is unfinished, or a question waits.

#### Scenario: A sleeping conductor is read

- **WHEN** the user opens a sleeping conductor
- **THEN** its conversation is shown and no program is started

#### Scenario: Only cloud work is left

- **WHEN** the only parts at work are on other machines
- **THEN** the program here closes and the parts keep running

### Requirement: News from other machines wakes a conductor once

What ends on another machine SHALL wake a sleeping conductor once, with the news that arrives close together in one turn, and a restart of the app SHALL neither lose nor repeat it.

#### Scenario: Two parts end within seconds

- **WHEN** two parts end close together
- **THEN** the conductor is given one message naming both

#### Scenario: The app restarts before it was told

- **WHEN** the app stops between the end of a part and the delivery
- **THEN** the conductor is told after the restart, once

### Requirement: Free memory chooses the machine

When the free memory of this computer is under the threshold in Settings (4 GB unless changed), a new part SHALL NOT start here: a part that can run elsewhere goes there and says why, one that needs this computer waits and says why. A choice made by hand wins, and no running child is stopped for memory.

#### Scenario: This computer is short of memory

- **WHEN** a plan is made while less than the threshold is free
- **THEN** parts go to other machines with the reason "Máy nhà hết RAM"

### Requirement: Few conductor programs at once

No more conductor programs than the limit (3 unless changed) SHALL run here at once. Over it, an idle one SHALL sleep at once; with none idle the message waits and the card says so.

#### Scenario: A fourth conductor is spoken to

- **WHEN** three programs run and none is idle
- **THEN** the message waits, the card says it waits for a place, and it is delivered when one frees

### Requirement: A conductor can carry few tools

Each conductor SHALL be either lean (only the tool servers the user ticked) or full (as before). A new one is lean, one made before stays full. Only the names of servers are read; no configuration value is read out, shown or logged.

#### Scenario: A lean conductor starts

- **WHEN** a lean conductor with no server ticked starts its program
- **THEN** no tool server of the user is started

### Requirement: One conductor across this computer and two others

A conductor SHALL be able to have one part here and parts on two machines, pass messages between them, show a part whose machine is lost as unknown and let the user move it, take each part back on its listed branch, and merge only after the user agrees.

#### Scenario: A machine is lost midway

- **WHEN** a cloud machine stops answering
- **THEN** its part shows "chưa rõ" and can be moved to another machine

### Requirement: Plain sessions are only put to sleep by hand

The tidy screen SHALL list sessions left quiet for long with how long and how much memory, and SHALL close only the ones the user ticks. A session that works, asks or runs a background command cannot be ticked.

#### Scenario: A quiet session is put to sleep

- **WHEN** the user ticks it and presses "Cho ngủ"
- **THEN** it is closed and its card can reopen the same conversation

### Requirement: The engine costs almost nothing while nobody works

The engine SHALL read only what is new from the activity ledger, and SHALL NOT send over its own
pipe a state the reader already holds.

#### Scenario: A busy ledger and nobody at the board

- WHEN another tool writes an event each second into a large ledger
- THEN each refresh reads the new events only and writes no temporary file

#### Scenario: Nothing changed

- WHEN the work items state is published twice with the same content
- THEN only the first is sent

### Requirement: The conductor directs and reports

The conductor SHALL give every piece of work to a part, and SHALL report each part when all have
ended. Where the app can tell the conductor's own tool call from a subagent's, it SHALL refuse the
conductor's file edits.

#### Scenario: The conductor edits a file

- WHEN the conductor itself asks to edit or write a file
- THEN it is refused and told to give the change to a subagent
- AND the same request from a subagent is judged as before

#### Scenario: A part fails on another machine

- WHEN a part that runs on another machine ends as failed
- THEN the conductor is told, so its report lists it as not done

### Requirement: Cloud first

Where the user chose nothing, a part SHALL run on another machine. It SHALL stay on this computer
only when it needs this computer, when no machine can take this project, or when every such machine
is full and this computer has a free place and enough memory.

#### Scenario: A new part and a free machine

- WHEN nothing was chosen and a machine that is ready has room
- THEN the part goes there with the reason "Ưu tiên cloud"

### Requirement: Only a ready machine is picked

The app SHALL not pick by itself a machine seen to lack the repository, a `cloud-giao` that can
report, or over 1 GB of free disk, and SHALL say in the plan what it lacks. A name two accounts have
SHALL not be used.

#### Scenario: A machine without the repository

- WHEN a machine that is awake lacks the repository
- THEN no part is sent to it and the plan says so

### Requirement: The conductor says what stays at home and why

The conductor SHALL be told which kinds of work go to another machine and which stay, SHALL give a
short reason for a part that stays, and SHALL not open a machine session for a tiny part.

#### Scenario: A part that needs a secret

- WHEN the plan marks a part as needing this computer and says why
- THEN the plan shows that reason

### Requirement: What came home is tidied away

A part's session, worktree, local branch and record on its machine, and the two branches its press
pushed, SHALL be removed only when the session reported it was done, its branch was fetched here,
and that commit is part of the branch open here. The machine SHALL check the commit, the record and
a clean worktree itself, and SHALL never force. Anything else SHALL be kept and shown with why.

#### Scenario: A commit added after the work came home

- WHEN the machine's worktree is past the commit that was merged
- THEN nothing is removed and the reason is shown

#### Scenario: The machine sleeps

- WHEN the machine is silent
- THEN the clean-up waits, over a restart too, and no machine is woken for it

### Requirement: Which machines may take work

A machine other than this computer SHALL take work only after the user switched it on. A sleeping
machine SHALL count as free to take work, and SHALL be woken only when work is given to it. A
machine not signed in to Claude SHALL not be picked. A machine holding three sessions, the app's or
not, SHALL count as full.

#### Scenario: The idlest machine sleeps

- WHEN a switched-on machine sleeps and is picked
- THEN the plan says it will be woken, and nothing wakes it before the press

### Requirement: Parts elsewhere are followed without a page

The server SHALL look at unfinished parts by itself, with no page open and after a restart, and
SHALL start no program for this while nothing is unfinished and nothing happens.

#### Scenario: The window is closed to the tray

- WHEN a part reports done while no page is open
- THEN its job becomes done

### Requirement: One head conductor

The app SHALL keep exactly one head conductor, above every other, once there is a project. It SHALL
run in an empty folder of the app and SHALL have no tool that changes files or runs commands.

#### Scenario: Saved conductors of an earlier version

- WHEN the app opens a file that has conductors and no head
- THEN a head is made above them and each keeps its folder, chat and settings

#### Scenario: Removing the head

- WHEN the head is asked to be removed while it has a project
- THEN it is refused with the reason

### Requirement: A project can hold several repositories

A project SHALL list its apps, found below a folder that is not itself a repository and editable by
the user. Work named for an app SHALL run and be pushed in that app's repository.

#### Scenario: A workspace with three repositories and old copies

- WHEN a project folder holds Backend, Web, App and `Web.worktrees`, `_archive`
- THEN its apps are Backend, Web and App

### Requirement: The head gives work to projects

One press on the head's plan SHALL send each part to the project it names, once, also over a
restart. A busy project SHALL take it after its present work. Each project SHALL report back.
Stopping the head SHALL stop only what it gave.

#### Scenario: A busy project

- WHEN a part is given to a project that works
- THEN it waits and starts when the project is free

#### Scenario: A push

- WHEN a project's plan would push a branch
- THEN the user is shown the branches and presses before anything is pushed

### Requirement: Lasting workers

A project conductor SHALL give its work to workers that last: each with a name, a face, a role, a
repository, its own session and notebook. It SHALL make one when its plan needs one and SHALL use
the same one again for the same role and repository. A worker SHALL have a process only while it has
work, and SHALL stay in the tree when it has none.

#### Scenario: The same repository twice

- WHEN two plans one after the other have work for the Backend repository
- THEN one worker does both, going on with its session

#### Scenario: Two works for one worker

- WHEN a worker is given work while it works
- THEN the second waits its turn

### Requirement: A worker remembers

What a worker, a project and the head learned SHALL be kept in notebooks on this computer, with a
date and a source, filtered of keys and passwords, readable and editable by the user. A session
SHALL be replaced by a new one only between two works, and only after its notes were saved.

#### Scenario: Saving the notes fails

- WHEN the notes cannot be written
- THEN the session is kept and not cleared

#### Scenario: A key in the notes

- WHEN a worker's notes hold something that looks like a key
- THEN it is not written

#### Scenario: Another machine

- WHEN a worker's machine is full or off
- THEN it goes on elsewhere from its notebook and branch

### Requirement: One tree on the canvas

The canvas SHALL show one frame with a tree of head, projects, workers and running work, SHALL show
ordinary sessions only behind one button, and SHALL fit the whole tree when opened.

#### Scenario: Seven projects and twenty one other sessions

- WHEN the canvas is opened at 375, 768 or 1440
- THEN the tree is in view and no name is cut inside a word

### Requirement: No work is lost

The app SHALL NOT drop, close or forget work it does not know the user gave up. A record it cannot
read SHALL be kept aside and said.

#### Scenario: A part waits while a new plan comes

- WHEN a pressed part waits for a machine and the conductor writes a new plan
- THEN the part still waits

#### Scenario: The list of conductors is lost

- WHEN a part's conductor is unknown to the app
- THEN its session is left running

### Requirement: What the user forbids stays

The user's bans and limits SHALL be kept word for word apart from any summary, given to a conductor
or worker at every start and handed down to every child. Only the user SHALL change them.

#### Scenario: After compacting and a new session

- WHEN the user said to leave a folder alone and the session is compacted or replaced
- THEN the same words are in its input

### Requirement: A check is made by one who did not do the work

Each check of a work SHALL run in a new session given the criteria, the commit and how to test, and
SHALL count only with the command and its exit code.

#### Scenario: A worker says it is done

- WHEN there is no commit or the check did not end with code 0
- THEN the work is not shown as done

### Requirement: One box asks the user

Questions from below SHALL be gathered in one box at the head, kept over a close of the app, and
each SHALL count one answer. Merge, push, deploy, secrets, deletion, money and a change of scope
SHALL be answered only by the user, one by one.

#### Scenario: All as suggested

- WHEN the user takes all suggestions while a push is asked for
- THEN the push still waits for its own answer

### Requirement: Work side by side only when apart

A new work for a busy worker SHALL run beside it only when it touches other files and needs no
result of it; else, and in doubt, it SHALL wait.

#### Scenario: The same file

- WHEN the new work changes a file the running one changes
- THEN it waits
