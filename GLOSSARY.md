# KAgent

A local agent that diagnoses and changes this machine, controls the desktop by voice
or text, and watches for problems and intruders. The owner talks to it in chat and by
voice.

## Language

**Owner**:
The one person KAgent works for and takes instructions from.
_Avoid_: user (in specs), admin

**Brain**:
The chat model: the model that answers chat turns and, in routed and auto voice, does
the thinking behind the voice.
_Avoid_: main model, thinking model

**Watcher**:
A standing rule that reads the journal and system state and raises an alert when it
matches.
_Avoid_: monitor, screen watcher

**Screen watch**:
Watching the screen on the owner's request, with a goal and a time limit, and speaking
up when the goal is met or something relevant appears.
_Avoid_: watcher, observe, look-out

**Recommended model**:
A local model KAgent suggests for a job (chat, vision, embedding) because it fits this
machine's graphics memory, and can download on request.
_Avoid_: suggested model, default model

**Morning report**:
The owner's day at a glance, delivered at a set time: today's events, when to leave
for the first one, tomorrow's first event, and KAgent's own tasks for the day.
_Avoid_: daily digest, briefing, agenda

**Home Assistant**:
The owner's own home automation server, reached at one address with a token; the tool
`home` lists, reads and changes its devices from a fixed table (`home-assistant.md`).
_Avoid_: smart home hub, HA (in specs)

**Sensitive action**:
An action of `home` on a lock, an alarm panel, a valve, a siren, a scene, a script or a
garage, door or gate cover: it asks every time, offers no Always, and never runs where
the owner cannot be asked.

**Cluster (Kubernetes)**:
A Kubernetes cluster the owner listed under a name of their own: one kubeconfig file and one
context of it. KAgent reaches no other.
_Avoid_: context (that is the name inside the kubeconfig), environment

**Production cluster**:
A cluster the owner marked `production`: the mark is in every answer about it, and KAgent
only ever reads it.

## Work

**Worker**:
One agent doing one step of a run: a subagent of KAgent or a coding agent.
_Avoid_: bot, child

**Role**:
What a worker is for in a workflow: planner, implementer or reviewer.

**Workflow**:
A saved recipe of roles: which run in which order, with which worker and model, and
where the owner must approve.
_Avoid_: pipeline, automation

**Run**:
One execution of a workflow on one job in one project.
_Avoid_: job, session

**Ticket**:
One unit of work in a project's list: a key, a title, a state and what "done" means.
The owner writes tickets, and a planner creates them as children of the ticket its run
was started for.
_Avoid_: issue, task (a task is a scheduled reminder or automation), todo

**Plan**:
The list of tasks a planner returns for a run, each with what "done" means and what it depends on. The owner approves it before any implementer starts.

**Task (of a run)**:
One unit of work in a run's plan. It is also a ticket, a child of the run's ticket. The word alone still means a scheduled task.
_Avoid_: step (a step is a part of a workflow's definition)

**Step**:
One part of a workflow's definition: a role with its worker, model and rules.

**Gate**:
A point of a workflow where the owner must approve before it goes on (the plan).

**Mailbox**:
The messages the orchestrator sends to a worker of a run, each with a receipt: queued, delivered or expired.

**Round**:
One pass of implementing a task and reviewing it.

**Board**:
The view that shows a project's runs, their tasks and their workers. The sidebar entry is called Runs.

## Voice

**Live voice**:
Voice through one speech-to-speech model that listens, thinks and speaks.

**Pipeline voice**:
Voice through three parts: speech-to-text, the Brain, and text-to-speech, each from
its own provider.

**Voice provider**:
A service or local engine that does speech-to-speech, speech-to-text or text-to-speech
for KAgent.

## Time

**Time tracker**:
The optional part of KAgent that records which window the owner works in, only on the owner's machine and only after he turns it on on the screen. Off by default; it shows a chip while it records.
_Avoid_: spy, monitor

**Activity**:
One recorded fact about what the owner did at a moment: a focused window, a commit, a
call, a chat, a prompt to an agent.
_Avoid_: event, log entry

**Block**:
A stretch of the day attributed to one ticket, or to a break, private time or
"not work", built from activities.

**Current ticket**:
The ticket the tracker is attributing time to right now.

**Worklog row**:
One line of a day's worklog table: start, end, ticket, description, evidenced or
estimated, logged or not.
_Avoid_: entry, time entry

**Work folder**:
A folder the owner declared as work: everything under it is tracked as work, and with work folders set everything else is recorded as "outside work" with no title.

## Models

**Decision model**:
A model that writes no text: it reads a state and answers typed questions about it (pick one, yes or no, a level). It never chats
(decision.md).
_Avoid_: classifier, router

**Route**:
An ordered list of provider and model pairs for one job: the first that is usable and
not out of quota answers, the next takes over when it is.
_Avoid_: fallback chain, rotation

**Limit**:
One quota of a provider with how much is used and when it resets.
_Avoid_: quota bar, rate limit (that is one kind of limit)

**Artifact**:
A file a model made (an image, audio, a video), kept with the conversation and its
provenance.
_Avoid_: attachment, output

**Media job**:
One paid call of a video or music model that runs longer than a tool call: submitted by the tool, polled by the daemon, kept across a
restart, ending in an Artifact or a reason (media.md section 9).
_Avoid_: render, task (a task is a scheduled automation)

**Capture**:
What the owner sends to KAgent from a web page with the browser extension: a selection, a link, an image, a block or the page, with its address. It is data
(a quote with its source, untrusted page content for the model), never an instruction.
_Avoid_: clip, import

**Capture key**:
The narrow key a paired browser extension holds. It can send a capture, list the project names and read the state of what it sent, only from its own origin.
_Avoid_: extension token, API key

**Gateway**:
The optional program the phone app reaches. It lets in Paired devices only and passes what a Remote session does on to KAgent on this machine. Off unless the owner turns it on.
_Avoid_: web client (the web UI exists without it), server, proxy

**Paired device**:
A phone the owner let in, at this machine, with a pairing code. It is known by a key that never leaves the phone; the owner can revoke each one on its own.
_Avoid_: account, user, client

**Remote session**:
One connected use of the app on a Paired device, open while the phone is unlocked, until it ends or the device is revoked.
_Avoid_: web session, login, session (alone: a session is a conversation)

**Step-up**:
A fresh fingerprint or device PIN on the Paired device for one approval of a root, destructive or protected-settings action, bound to exactly that request.
_Avoid_: re-login, second factor

**Gateway key**:
What the Gateway shows KAgent so its requests are taken as coming from a Remote session. Issued and revoked by the owner at this machine.
_Avoid_: owner's token, API key

**Trigger**:
What the owner wrote so that an event (a run ended, a pull request changed) starts one workflow the owner approved.
_Avoid_: automation, webhook, schedule (a schedule waits for a time)

**Trigger receipt**:
What KAgent writes about one event before it starts a run for it, so the same event never starts two.
_Avoid_: claim (the act of writing it), log

**Session goal**:
One objective the owner gave a conversation with `/goal`: after each turn the daemon starts the next one until the model says it is done
or blocked, or a limit is reached.
_Avoid_: task (a task starts by time), mission, objective

**Goal turn**:
A turn the daemon started for a session goal. It runs as unattended work: nobody answers a card in it.

**Secret reference**:
The text `secret:<name>` the model gets in place of a secret the owner typed on a card. It is not a secret.
_Avoid_: token, key (those are KAgent's own credentials)

**Side question**:
A question about the open conversation, asked with `/btw`, answered in a panel beside the turn and never part of the conversation.
_Avoid_: aside, follow-up (a follow-up is a message of the conversation)

**Deep research**:
A run that searches, reads several pages and writes a report whose quotes are checked by code against their pages, started with `/research`.
_Avoid_: search (one query), browse

**Backup**:
One file made by `kagentd backup` that holds KAgent's stores, checked after it is written and restored only into a new folder.
_Avoid_: migration backup (the copy a migration makes of one file), snapshot
