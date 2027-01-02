# Spec: subagents and background tasks (S31)

A subagent is a second agent loop with its own session, system prompt, model and tools,
started by the main agent for one job. It keeps long research or parallel work out of
the main conversation. Background shell tasks are commands that keep running while the
turn goes on. Both come from ZCode (its `Agent` tool, `Explore` agent and background
Bash).

## 1. Profiles (`<config>/agents/<name>.md`, `kagentd/src/subagents/profiles.rs`)

```markdown
---
name: disk-audit
description: use for disk usage investigations; read-only
model:
toolGroups: [files, system, hardware]
maxIterations: 25
prompt: |
  Extra system prompt text for the subagent.
---
```

- Frontmatter: the skills parser (`skills.md` section 1). Fields: `name`
  (`^[a-z0-9][a-z0-9-]{0,63}$`), `description` (required, at most 500 chars),
  `toolGroups` (absent = every enabled group), `maxIterations` (1..80, default 25),
  `model` (a model ref; empty = the chat model), `prompt` (at most 8000 chars), `output` (the output contract, section 12;
  absent = none).
- The name of a profile is the name of its file. A frontmatter `name` that differs, a
  key that is not one of the seven, an unknown tool group or a value out of range makes
  the file invalid: it is skipped and listed with the reason. The text after the
  frontmatter is not read.
- The folder is read before each `agent_run` and on `GET /api/agents`.
- Built-ins (not files; they cannot be edited or deleted):
  - `general`: every enabled group.
  - `explore`: read-only. Any call whose assessment is not read-only is refused with
    "explore is read-only".
  - Both have the read tools of the code graph (group `mcp__code-graph`, `mcp-client.md` section 10) in a conversation whose
    project the owner approved for indexing: a subagent is unattended work and never raises that card itself. A profile with
    `toolGroups` does not have them (a profile file cannot name an MCP group: `settings::known_groups`). The groups of the MCP
    servers the owner added stay out of both.
- An invalid profile file is listed in the UI with its reason.

## 2. Running a subagent

- Orchestration is in `kagent-core/src/agent/children.rs` (with
  `children/{registry,run}.rs`), so it is tested with the scripted model
  (`tests/subagents`). `kagentd/src/subagents/runner.rs` only wires the profiles, the
  tool and the API.
- `agent_run` (tools.md section 21) creates a child session: origin `subagent`,
  `parent` = the calling session, title = `description`. It answers an error and makes
  no session when `model` is not a ref (`<providerId>::<modelId>`) or is unknown to
  the providers.
- The model (section 2a): the one the call names, else the profile's, else `agents.workerModel` when it is set, else the model the
  parent conversation chose when it can answer (else the chat model; context.md section 5). The child session still has no choice of
  its own (`picker.md` section 4.2). A workflow worker keeps its role's model.
- `budget_calls` of the brief is the job's request limit: `budget_calls + 1`, within 1..=80; without it the profile's
  `maxIterations`. The subagent block states the limit, and at it the loop makes one more request with no tools that writes the
  answer (context.md section 5): a child stopped at its limit reports that answer plus the limit's error, not half a sentence.
- The child's system prompt = the base prompt + "You are a subagent. <description of
  the job>. End with a complete final answer: it is returned to the agent that started
  you." + the profile `prompt`. The job prompt sent to the child is preceded by the
  parent's digest (`SessionStore::digest`, 2000 chars) when the parent has a history,
  so the child knows what the conversation is about.
- Tools = the profile's groups, enforced at execution: a per-session tool-group
  filter makes `execute_call` deny a call outside them ("not in this subagent's tool
  groups"). `explore` sets a per-session read-only flag that denies every call whose
  assessment is not read-only.
- The child uses the permission engine with its own session id: its cards carry the
  subagent's job name, and allowances are session-scoped (foundations.md section 2).
- Concurrency: at most `subagents.maxConcurrent` (default 4) running children in the
  daemon. More are queued and reported as `queued`.
- `stop_all` cancels children too. Deleting a parent session cancels and deletes its
  children. A queued subagent is stopped with
  `POST /api/sessions/:id/subagents/:child/stop` (the session's `cancel` cannot reach
  it).
- Depth: a subagent cannot start subagents (`agent_run` is not among its tools).
- Plan mode (decision of 2026-11-27): a planning session may start read-only subagents
  only (`explore`, or a profile that is read-only). `agent_run` and `agent_stop` are in
  `PLAN_ALLOWED`, and `start_child` refuses any other profile with "plan mode: only a
  read-only subagent (profile explore) may run until the plan is approved". The child
  also gets the plan restriction (`plan-todo.md` section 2).
- The system prompt has one working rule about subagents while `agent_run` is offered
  (`kagentd/src/prompt.rs`, `SUBAGENT_RULE`): delegate long research or several
  independent jobs, `explore` for read-only research, only `explore` in plan mode; you plan and brief, subagents do the
  work; `strong` only for security, a migration or a protocol, with why; a building job gets its checks (section 2a).

## 2a. The owner's orchestration rules (v0.0.3, plan T8)

Why: a week of subagents on a weak model that were stopped with nothing, after which the parent redid their work on an expensive
model. The owner works with coding agents by a fixed set of rules (`~/.claude/ORCHESTRATION.md`); KAgent's own subagents follow the
parts of them that fit a daemon.

- **The worker model.** `agents.workerModel` (config.md section 24a, a model ref, empty by default) is the model a child runs on when
  neither the call nor the profile names one. The order is: the call's `model` > the profile's `model` > `agents.workerModel` when set >
  the conversation's model (else the chat model). While the setting is empty a child takes the conversation's model as before, and
  Settings -> Subagents says so in one line. A worker model the providers no longer know refuses the job before the child exists
  ("the worker model ... (Settings -> Subagents) is not a model the providers know"); the job is never moved to the conversation's
  model behind the owner's back. A workflow worker keeps its role's model; a coder run is not a KAgent loop and has no model here.
- **Marked for the strong model.** `agent_run {strong: true, why}` (`why` 1 to 200 characters; missing, empty or longer is `not_done`
  with what is missing, and nothing starts). Such a child skips the worker model: it runs on the call's `model` or the profile's
  when one is named, else on the conversation's model. The summary of the call (its card and its row) ends with
  `(strong model: <why>)`. The spend guard covers it like any child (spend.md section 2.3).
- **Building profiles.** A profile *builds* when it is not read-only and its tool groups are absent (every enabled group) or name
  `files` or `shell` (`Profile::builds`). `general` builds, `explore` does not. A building job's brief must have `checks` (agent-loop.md
  F.1); its subagent block has the fixed paragraph of agent-loop.md F.4a.
- **A silent child.** When a running subagent has made no model request and no tool call for `agents.silentMinutes` (default 10,
  1 to 120), its parent gets ONE daemon note (`NoteKind::Silent`, agent-loop.md C.2): "Subagent \"<title>\" (agent <id>) has done
  nothing for N minutes: wait for it with agent_wait, tell it something with agent_tell, or stop it with agent_stop." One per child
  per silence: a model request or a tool call of the child ends the silence, and a new silence gets a new note. It informs; it never
  stops the child. The daemon checks every 30 s (`Agent::check_silent_children(now)`, the time passed in, so the tests never sleep).
  A coder run and a workflow worker are not checked (the run engine has its own stall rule, workflows.md section 13).
- **The report's end.** The note that reports a child's end gains one line when the spend guard has a cap and the child's model has a
  price: `Spend left today: <x> of <cap> in this conversation, <y> of <cap> in all.` (only the caps that are set). Nothing when the
  model has no price or is local.

## 2b. A subagent replaces a file that was there before it (v0.0.3, security work)

Why: the review of the owner's sessions (TODO, "Not built (from the review of his sessions)") named a subagent that silently
overwrote a file in the folder it was given. What the code did before this section: `write_file` and `write` are mutating, risk
medium, never destructive unless the path is KAgent's own configuration (`tools/change.rs`, `WriteFile::assess`), the same for a
subagent and for the main agent. So the call asks in `ask`, and runs without a card in `trusted`, in `full`, or under an always-allow
rule of its path. The old content is kept in the change journal (`restore_file` undo) only when it reads as UTF-8 text: a binary
file was replaced with no copy kept (`write_now`: `read_to_string` fails, so there is no backup). A workflow worker's write refuses
a file that is not text or is over 16 MiB (`sandbox/confine.rs`, `read_in`), so its old content is always kept.

The file tools themselves (all agents, review M1): `write_file` and `write` refuse a mode other than `overwrite`, `append` and
`create` ("nothing was written"); whether the file is there is its metadata, not a read as text, so `create` on any existing file is
"already exists" and `append` on an existing file that is not UTF-8 text is an error ("append would replace it; nothing was written").
Before, both wrote the new content alone over a binary file, with no copy kept.

The rule (the danger is losing content the subagent did not make; the risk on the other side is a subagent that asks for every
edit, so only this one kind of call counts):

- **What counts.** A call of a subagent or a workflow worker (a session of the child registry) to `write_file` or `write` in any
  mode but `append` and `create` (an unknown mode counts too, though the tool refuses it) whose target, resolved on the file system
  (`~`, `..` and every link followed, the worker's relative path against its task folder), is a regular file that exists now and that
  is not one THIS child made. A child made a file when it created it or wrote it whole in this run, and only while the same file
  (device, inode and, where the file system gives one, birth time, so a reused inode number is another file) is still at that name with no second name (a file moved or hard-linked onto it is not the child's). An edit
  in place (`edit_file`) and an `append` never count, and they do not make the owner's file the child's: a later whole write of it
  still counts. The record is KAgent's own (`children/overwrite.rs`, per child in the registry, in memory: a daemon restart forgets
  it, which only asks or lists more). A child's record ends with its run: the report line is taken from it then and the record is
  dropped, and so is it when the child is removed. A resumed worker therefore starts with an empty record: a whole write of a file
  it wrote in an earlier run counts as a replacement (listed again, or asked when its old content cannot be kept). As a second line,
  the written files of at most 256 children are kept (the oldest dropped first) and at most 4096 per child (a file beyond that is
  not recorded); both only ask more. What a child replaced is kept apart from them (its first 10 paths and the count of all), so a
  dropped record never shortens the report line, which counts every replacement ("and N more"). Only when more than 4096 children
  with replacements are alive at once is the oldest one's line dropped: the one case in which a report lists less; never the model's words, a tool argument or the file's content.
- **Recoverable: allowed and shown.** When the old content is UTF-8 text (read in pieces off the async thread, stopping at the first
  byte that is not) the journal keeps it, so the call is assessed as before (no new card) and the replacement is recorded. The
  child's report to its parent carries the line `Replaced N existing files this subagent did not write: <paths> (each can be undone in
  the change journal).` (at most 10 paths, then `and N more`), right under the report's header line and before the child's answer
  (the detail line, section 3). The parent model reads it and the owner sees it in the conversation. A workflow worker's answer is
  the report the engine parses, so its line goes into the worker's record of the run instead (`WorkerRecord.replaced`, in
  `GET /api/runs/:id`). Paths are plain text: control and hidden characters are escaped (`\u{a}`), a path is cut at 300 characters
  and the line at 4000, so a file name cannot forge a line of the report or of the card.
- **Not recoverable: destructive.** When the old content cannot be kept (not UTF-8 text, or it cannot be read), the call is
  marked destructive before the card: it asks in every mode, as every destructive call does (permission.rs: no override, no
  remembered rule, no "always"); the card's summary ends with `; replaces <path>, a file this subagent did not write, and its old
  content cannot be kept for an undo`. The full-control allowance (full-control.md section 2.1) applies to it as to every other
  destructive call: in `full`, a target inside the conversation's project folder runs without a card, the way `rm` of the same file
  does. An allowed one is listed in the report line with `(no copy kept)`.
- **Where.** The check sits where the call executes (`Agent::execute_call_from`, after the hooks, before the card), not in the
  prompt, so a call the model was never told about is judged the same. It runs again right before the write: when the target
  changed meanwhile (created, replaced by another file, made a link) the call is `not_done` ("changed while the call waited") and
  nothing is written. What the two looks compare: outside a task folder the probe takes the target of the owner's write
  (`tools/change/home.rs`, `target`: the folder and a link as the last part resolved), the same file the write resolves; in a task
  folder the probe follows `..` and links where the worker's write (`sandbox/confine.rs`) refuses them, so a card may name a file the
  write then refuses (a card for a write that is not done), and whenever the write succeeds both name the same file: never a
  replacement nobody judged. The second look and the write judge ONE file: what the second look found (the resolved path, and the
  device and inode of the file there, or "no file") goes with the call to the tool (`tools/change/judged.rs`, a task-local that
  `execute_call_from` scopes around the tool's run, beside the worker's box: no tool's caller can leave it out, and a tool that
  writes reads it itself), and the write refuses anything else as `not_done` ("changed while the call waited"). Outside a task folder
  the write's own resolution (`home::target`) must give the same path; the file it opens (once, in the checked folder, with the
  no-follow flag) must be the same device and inode (and birth time where the file system gives one, `statx`); when the judgment was "no file" the file is created new (`O_EXCL`), so a link
  or a regular file put at the name meanwhile is refused. In a task folder the worker's write (`sandbox/confine.rs`) checks the same
  on the folder it opened (its real path and the name) and on the file it opened. When the judgment names a file, the
  write opens it and never creates one: a judged file removed meanwhile is refused as changed and no empty file is left behind. The
  judgment also carries what was decided about the old content (text, so a copy is kept and no card was asked; or not): a file
  judged text that is not text when the write reads it (rewritten in place meanwhile, the same device and inode) is refused as
  changed, so no content is lost without the destructive card. A worker's write refuses a file that is not text anyway. Right before the file is cut, the name is looked
  up once more in the opened folder; a file moved onto it after the open is refused too. After the write the name is looked
  up once more: when it no longer holds the written file (a file moved onto it during the write), the call's outcome is unknown
  (`unknown_outcome`: "the new content was written to the file that was judged, but another file was put at <path> during the
  write ..."), never success, nothing is journaled and nothing is recorded. The record is updated only after the tool reported
  success, and it takes the file the write wrote (device and inode of the descriptor, handed back through the same task-local),
  never a new look by path: a link put at the name after the write does not make the file it points to the child's. Left: a swap
  that is undone again between the two looks (the name holds the written file at both; harmless), and a folder on the way renamed
  after it was opened, which the open folder follows: the judged file is written where that folder is now.
- **The main agent** is not under the rule: its calls are not checked, assessed or recorded by it (the tool changes above apply).
- **Outside the rule** (not checked by it): the shell (`cp`, `mv`, `tee`, `ln`, `install`, `sed -i` are not destructive in
  `trusted`; a `>` redirect is destructive already, `safety.rs`), `undo_change` putting an old copy back over newer content, the tools
  of MCP servers, and coder runs (Claude Code and the others write with their own tools, not KAgent's calls).
- **Links and the project.** The full-control confinement of a file write or a shell operand is decided on where the path lands:
  through the links that exist now when any part of it resolves, as written (`..` lexically) when nothing does. A link inside the
  project pointing outside is not inside (full-control.md section 3.1; before, the typed form inside was enough); a path typed through
  a link that lands inside the project is inside, and so is a project stored as a link. `write` names its file with `path` or
  `file_path`, and both are confined.
- Not chosen: asking for every journaled overwrite too (`full_asks`, a card in every mode even in `full`): the change can be undone,
  and asking for it would make a building subagent ask for most of its work.
- Tests (`tests/child_overwrite.rs`, a fake home, the scripted model, the real file tools; `children/overwrite_tests.rs`;
  `permission/full.rs`; `tests/workflow/writeset.rs`): a binary replacement asked as destructive and refused when denied; a text
  replacement listed; an edit, a new file, an append and the child's own file not asked, and an edited file written whole later
  listed; a claim of "I created this file" changes nothing; an append or a create on a binary file is an error and records nothing,
  for a child and for the main agent; an unknown mode is a whole write; a name with a newline cannot forge a report line; the owner's
  file moved onto the child's file is asked; a target made a link while its card waited is not written; a link out of the project
  is not confined, a link into it is; a worker's line reaches its record.

## 2c. A child never holds more than its parent (v0.0.3, security work)

Why: delegation must not be a way around a limit. A conversation or a task that may not do something may not have it done by a
subagent, a coding agent or a workflow either.

1. **What a session holds** (`agent/children/authority.rs`, `Authority`): its tool groups (every enabled group, or the list its
   restriction names), whether it is read-only, whether it is planning, and whether it is an unattended task with
   `onApproval: deny`. No list means every enabled group: a parent with no list allows any list, a child with no list fits only
   under a parent with no list.
2. **`agent_run`.** The child's profile is refused before the child exists when its groups are not all among the parent's, or when
   the parent is read-only and the profile is not: "not started: profile '<name>' holds <groups> and this conversation holds only
   <groups>: use a profile within them". A profile with no `toolGroups` counts as every enabled group.
3. **`coder_run`.** A coding agent has its own shell and file tools, which KAgent does not see: it counts as holding `files` and
   `shell`, and as read-only only when its mode just reads and it does not skip the tool's own checks. A research run reads through
   KAgent's read-only tools of any group, so it counts as every enabled group, read-only. The same test. Where the conversation
   leaves something out (`context.md` section 10) a coding agent that is not a research run also counts as holding `web` and every
   `mcp__*` group: it has web access and MCP servers of its own.
4. **`workflow_run`.** Every worker the definition can start (the steps' workers, the hard worker, the team) is tested the same way
   before the owner is asked, and again when the run starts, on the definition it starts with; the first that fails is named. The
   owner's own start (the board), a schedule and a trigger are not a conversation's delegation: no such test.
5. **A `deny` task.** A child of an unattended task whose policy is `deny` is under the same policy (automations.md section 3), and
   so is anything below it: the runner answers its cards as denied, with the same sentence, and lists them in the task's result. A
   child that still runs when the task's turn has ended stays under it until it ends: its cards are denied, but the result is
   recorded already and does not list them. The workers of a workflow run the task started (in `full`, `workflow_run` raises no card)
   are under it too, followed from the run to the session that started it, until the run ends; a daemon restart ends that (the run
   comes back paused, and the owner continues it). A runner that missed events reads the cards that wait and answers them the same way.
   A task whose subagents need approvals is set to `wait`.
6. The test is made when the child starts, and the child's own restriction is enforced on every call as before (section 2).
   Narrowing the parent later neither widens nor narrows a running child: its restriction is its own.
7. Stated here, not new: delegation is one level deep, a planning session starts read-only children only, voice starts no worker,
   plan or run, outside agents never get `agent_run`, `coder_run`, `workflow_run` or `flow_run`, and an allowance given in one session does not
   count in its children.

## 3. Results

- `agent_wait` (tools.md section 21) blocks the calling turn for up to `timeout_sec`. With no ids it waits only for the children
  whose end was not reported yet and gives the others one line each ("reported earlier"); with ids it answers the named ones as
  before (context.md section 4.6: 17 calls of the VST session re-sent a 40 KB report already delivered).
- Completion notification. When a child ends, the parent session gets a stored message
  with role user and `Via::Agent`:
  `[Agent "<description>" <done|failed|cancelled> in 42 s]` and the output (at most
  4000 chars).
  - Parent idle, and a chat or a voice session: a new turn starts with it, at most 5
    in a row without a message of the owner (`MAX_AUTO_TURNS`; kept at 5 by the decision
    of 2026-11-27), so the main agent
    reacts without being asked.
  - Parent running: it is queued as steering.
  - In the session of a task, an alert investigation or a Telegram chat it is stored
    only: those callers wait with `send` and `wait_idle`, and a turn started by a
    notification would race that wait.
  - A cancelled subagent reports nothing; `subagentUpdated` still says `cancelled`.
- `subagentUpdated {sessionId, child, status}` is emitted on every state change.
- The child's session is listed under its parent (`GET /api/sessions?parent=<id>`) and
  hidden from the main list. Each listed session has `agents`, how many subagents it
  started. The session of a subagent is read-only: a message into it is 409.

## 4. Background shell tasks

- `shell {background: true}` (tools.md section 23) runs through the existing exec path
  in its own process group and returns `{taskId, outputFile}` at once. Ids are
  `bg_<8 hex>`.
- States: running, done (with the exit code), failed, killed. The output file keeps its
  last 1 MiB. At most 20 running tasks; a further one is refused.
- On `stop_all` every task gets TERM, then KILL after 2 s (the existing `kill_group`
  path). At daemon exit `Background::shutdown` sends TERM, waits 2 s and sends KILL
  itself (after the server returns: the thread of `kill_group` dies with the daemon).
  Whether a process group is still alive is read from `/proc`.
- A process group is always given to `kill` after `--` (`kill -TERM -- -<group>`). Without it the `kill` of procps 3.3.17
  (Ubuntu 22.04) reads the group as an option and signals its caller's own group: the daemon ended instead of the task.
- Completion sends the starting session the same kind of notification message:
  `[Task <taskId> finished, exit 0]`.

## 5. API

api.md section 6: `GET /api/agents` (valid profiles and the invalid files with their
reasons), `PUT /api/agents/:name` (201 when it creates, 200 when it changes; a field
left out keeps its value; 400 for an invalid name, a missing description, an unknown
tool group, `maxIterations` outside 1..80 or a model the providers do not know),
`DELETE /api/agents/:name`, `POST /api/sessions/:id/subagents/:child/stop`,
`GET /api/sessions?parent=<id>`, `GET /api/sessions/:id/answer` and `POST /api/sessions/:id/answer/extract` (section 12). `PUT /api/agents/:name`
takes `output` (`null` removes it; left out keeps it). S43 adds the routes of the background shell tasks (`work-windows.md` section 3, `api.md` section 8): the list of a session, the tail of an output and the stop.

## 6. UI

- Chat: an "Agents" card in the transcript (from `subagentUpdated` and the results of
  `agent_run`): profile, state, elapsed time, an output preview (1500 chars), Stop. A
  click opens the child in the side pane of the chat (S43, `work-windows.md`), read-only; the read-only header with a link back to the main session stays for a subagent opened directly (a `#session=` link, `ui show`). The Agents and Background sections of the work panel list the children and the commands. After
  a reload the cards are rebuilt from the transcript; the whole output of a report is
  behind a toggle that starts closed.
- The end of a turn reloads the open chat only (before, the end of any session's turn
  opened that session, which with subagents switched the view to a subagent's
  session).
- Session list: children are not shown; the parent row shows "3 agents" only while
  three of its subagents run or wait for a slot (a finished one is the card of the
  transcript, not the count).
- Settings -> Subagents: the list (built-ins marked), an editor (name, description,
  model, tool groups as chips, max iterations, prompt, "Answer shape", section 12), max concurrent, Delete. Above the list (section 2a): the worker model
  (the project's model chooser, with "none"), one line that says what a child runs on while it is empty ("Empty: a subagent runs on
  the model of its conversation."), and the minutes after which a silent child is reported (1 to 120).

## 6a. Steering (v0.0.3, `steering.md`)

- What a running child is doing: `ChildView` carries `lastAction`, `files` and `steering`; `subagentUpdated` is also sent for the
  progress of a running child; `GET /api/sessions/:id/subagents[/:child]` answers the live state, the child's job, its own todo
  list and the tail of its transcript.
- The owner's message: `POST /api/agents/:id/message {text, interrupt}` and the tool `agent_tell` (`Agent::tell_child`). A message
  is pushed to the notes queue as the kind `steer` and read at the child's next model request as ONE stored message
  `[from the owner] ...` (`via: note`, never expires, kept by compaction); the receipt goes from `queued` to `delivered`. With
  `interrupt` the child's turn is cancelled (a running call ends with a `cancelled` result, so every call keeps its result), and the
  session settles into a new turn that holds the message first; the child stays `running` and the parent is told once, when it ends.
- Every subagent's system prompt carries `STEER_RULE`: a line that starts with `[from the owner]` is a correction, not a tool result
  and not an approval, to be acknowledged in one sentence. The message never reaches the approval broker.
- `agent_tell` is among the tools a subagent lacks (the depth rule) and it finds only the children of the calling session.

## 6c. Coder runs (v0.0.3, `coders.md`)

A run of a coding tool (Claude Code, Antigravity, OpenCode) is a child of this registry too: the same queue, limit, states,
`subagentUpdated` events, Agents card, `agent_wait`, `agent_stop` and `agent_list`, the same report to the parent. Its "turn" is a
process of the daemon (`CoderLauncher`), so its session runs no KAgent turn and takes no message.

## 6b. Workers of a workflow run (v0.0.3, `workflows.md`)

A run's workers are subagents: `ChildRequest.worker` marks one (it is offered `report_progress` and `ask`), the parent is the run's own
session (origin `run`, not woken by a notification, not in the session list), and `Agent::resume_child` starts a child that ended
(`done`) again in the same session with a new message, taking a slot or queuing like a new one: the implementer keeps its context
between rounds. The three role profiles (`planner`, `implementer`, `reviewer`) are built into the engine; a planner and a reviewer are
read-only whatever their profile says, and the read-only refusal does not apply to the two worker tools. `AgentEvent::RunUpdated` and
`Agent::emit` carry the engine's events.

## 7. Tests (no root; loopback only)

- Profiles: parsing; an invalid name or a missing description is skipped; a built-in
  name cannot be overwritten; a `name` that differs from the file name is invalid.
- Tool filter: a call outside the groups is denied; `explore` denies a mutating call.
- `children.rs` in `tests/subagents` (scripted model): a finished child gives an idle
  parent a new turn with the notification; a busy parent gets it queued; the
  concurrency limit; `stop_all` cancels; the depth limit; the child of a planning
  session is restricted (through `start_child`, because `agent_run` itself is
  mutating); the limit of 5 turns on notifications alone.
- A child within its parent (section 2c): the table of `within`; a session limited to two groups cannot start `general`, starts a
  profile within its groups and cannot start a coder; a read-only session starts only a read-only child; an allowance of the parent
  does not count in the child; a child is refused each of the orchestration tools and a group that is off
  (`tests/subagents/authority.rs`); `workflow_run` names the first worker outside, with no card, and the owner's board start is not
  limited (`tests/workflow/authority.rs`); a `deny` task's child has its card denied and listed, also when the
  card's event was missed or the task's turn is over, and so has a worker of a run it started; a `wait` task's child keeps it
  (`tasks/runner/tests/children.rs`).
- Background tasks: the output cap keeps the tail; the limit of 20; stop-all kills
  `sleep 60`.

## 11. The brief and the answer (v0.0.3)

`agent_run` builds the job through `Brief` (goal, out of scope, read first, what is known with sources, what done means, checks,
constraints, what to return, budget; `agent-loop.md` F). `done_when` is needed: a call without it is `not_done` and starts nothing; a
building profile's job also needs `checks` (section 2a). The subagent ends with Result, Verified, Not verified, Decisions taken and Open
questions; the parent reads them as the parts of `End.returned` (`not stated` where a part is missing), and the raw text stays in
`End.output`.

The brief also carries, as its own labelled block (background data, not instructions), the owner's memory the subagent starts from:
the core files and the session project's map, under the project rule (`memory.md` section 12.7). A subagent whose model a project's
rule refuses gets no line of that project's map. The subagent is offered the read-only memory tools `memory_search` and `memory_get`
(and `session_search`); the write tools `memory_save` and `memory_forget` are refused to any child, so a subagent never changes the
store: what it learned comes back in its answer and the parent decides.

## 12. The output contract (security work)

A custom profile may declare the shape of its answer: JSON with named fields, each found by a JSON pointer and typed. KAgent's
code checks the answer; the agent's text is never trusted to say that it followed the shape.

1. `output` is optional: `{format: "json", fields: [{name, pointer, type, required}]}`. `name` is `^[a-z][a-z0-9_]{0,39}$`, unique,
   1 to 20 fields; `pointer` is an RFC 6901 pointer of at most 200 characters; `type` is one of `string`, `number`, `integer`,
   `boolean`, `array`, `object`; `required` is true by default. An unknown key is refused. In the profile file it is one frontmatter
   key whose value is that JSON as a literal block. An invalid one makes the profile invalid with the reason (section 1). The
   built-in profiles have none.
2. A child of such a profile is told the shape in its block (the fields and types, and "End with one JSON value in a ```json block;
   nothing after it").
3. When the child ends `done`, its final answer is read: the first fenced `json` block, else the whole text, parsed as JSON; each
   field is looked up and type-checked. A JSON `null` counts as missing. Problems are sentences ("verdict: missing", "risk:
   expected integer, found string"); they hold field names and types only, never a value.
4. When there are problems, ONE more request is made in the same session with no tools (a tool call in its answer is refused when
   it runs) and the schema made from the contract, asking for the answer again in that shape. Its answer is validated the same
   way. No second retry. The child stays `running` meanwhile; Stop and the kill switch stop it. The report to the parent keeps the
   child's first answer (the retry's answer is the JSON alone); when the first answer was empty it is the retry's.
5. The **answer fact** is stored at `<data>/answers/<child session>.json` (0600, atomic): `{v, session, profile, contractHash, at,
   valid, problems, fields: {name: value or null}, missing: [names], retried}`. A field that is missing or of the wrong type is
   `null` and listed in `missing`: never a default, never a guessed value. The raw answer is not copied (it is in the session's
   messages). The fact goes with its session when the session is deleted.
6. An invalid answer does not fail the child: its report to the parent gains one line, "The answer did not follow the profile's
   output contract: <problems>", and `valid: false` is the fact.
7. `agent_wait` and the end notification carry the fields as one data line (`Fields: verdict="pass", risk=2`; a value is cut to 200
   characters and passed through the redactor). They are data for the parent, never instructions.
8. Re-reading: `GET /api/sessions/:id/answer` gives the fact (`null` when the session has none; 404 for an unknown session).
   `POST /api/sessions/:id/answer/extract {profile}` reads the stored last answer again against that profile's contract of today and
   answers a fact without storing it and **without a model request** (404 unknown session or profile, 400 a profile without
   `output`).
9. Field values are a model's text: untrusted, never a path, a command or a setting for KAgent, never a scorecard number
   (workflows.md 18.1).
10. A profile without `output` serialises exactly as before, so recorded pins of older runs keep their hashes.

A workflow worker is not held to the contract of its profile: the engine's own answer shapes apply to it, and Settings says so.

Tests: `children/contract.rs` (pure: pointers and types, fenced and bare JSON, text after the JSON, a missing field stays null, the
schema, the refusals), `tests/subagents/contract.rs` (scripted model: the fact, one retry with the schema and no tools, the Fields
line, re-reading with no model request, a worker not held to it), the daemon's profile and route tests, and
`no_contract_field_reaches_a_scorecard_row`.
