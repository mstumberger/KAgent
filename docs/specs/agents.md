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
  `model` (a model ref; empty = the chat model), `prompt` (at most 8000 chars).
- The name of a profile is the name of its file. A frontmatter `name` that differs, a
  key that is not one of the six, an unknown tool group or a value out of range makes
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

The rule (the danger is losing content the subagent did not make; the risk on the other side is a subagent that asks for every
edit, so only this one kind of call counts):

- **What counts.** A call of a subagent or a workflow worker (a session of the child registry) to `write_file` or `write` with mode
  `overwrite` (the default) whose target, resolved on the file system (`~`, `..` and every link followed, the worker's relative path
  against its task folder), is a regular file that exists now and that THIS child has not written or created in its run. An edit
  in place (`edit_file`), `append` and `create` (which fails on an existing file) never count. Which files a child wrote is
  KAgent's own record (`children/overwrite.rs`, kept on the child in the registry: every successful `write_file`, `write` or
  `edit_file` of the child, by resolved path); never the model's words, a tool argument or the file's content.
- **Recoverable: allowed and shown.** When the old content is text the journal keeps it, so the call is assessed as before (no
  new card) and the replacement is recorded. The end of the child's report to its parent (the report's detail line, section 3)
  says `Replaced N existing files this subagent did not write: <paths> (each can be undone in the change journal).` (at most 10
  paths, then `and N more`). The parent model reads it and the owner sees it in the conversation.
- **Not recoverable: destructive.** When the old content cannot be kept (not UTF-8 text, or it cannot be read), the call is
  marked destructive before the card: it asks in every mode, as every destructive call does (permission.rs: no override, no
  remembered rule, no "always"); the card's summary ends with `; replaces <path>, a file this subagent did not write, and its old
  content cannot be kept for an undo`. The full-control allowance (full-control.md section 2.1) applies to it as to every other
  destructive call: in `full`, a target inside the conversation's project folder runs without a card, the way `rm` of the same file
  does. An allowed one is listed in the report line with `(no copy kept)`.
- **Where.** The check sits where the call executes (`Agent::execute_call_from`, after the hooks, before the card), not in the
  prompt, so a call the model was never told about is judged the same. The record is updated only after the tool reported success.
- **The main agent** is unchanged: its calls are not checked, assessed or recorded by this rule.
- **Links out of the folder.** The full-control confinement of a file write or a shell operand holds only when the path is
  inside the project as written AND through the links that exist now (every form `protect::forms` gives is inside the project, or
  the project's own resolved path); before, one form inside was enough, so a link inside the project pointing outside made a
  destructive write "confined" (full-control.md section 3.1 already said a link pointing outside is not inside).
- Not chosen: asking for every journaled overwrite too (`full_asks`, a card in every mode even in `full`): the change can be undone,
  and asking for it would make a building subagent ask for most of its work.
- Tests (`tests/child_overwrite.rs`, a fake home, the scripted model, the real file tools): a child replacing a binary file that was
  there before is asked as destructive in `trusted`, and refused when denied; a child replacing a text file that was there before
  runs without a card and its report lists it; a child's in-place edit, a new file, an append and a second write of a file it
  created itself are not asked and not listed; a claim of "I created this file" in the model's text or in the file changes nothing;
  a link inside the child's folder pointing to a binary file outside it is judged on the file it points to; the main agent's same
  binary overwrite runs as before. `permission/full.rs`: a link inside the project pointing outside is not confined.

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
- Completion sends the starting session the same kind of notification message:
  `[Task <taskId> finished, exit 0]`.

## 5. API

api.md section 6: `GET /api/agents` (valid profiles and the invalid files with their
reasons), `PUT /api/agents/:name` (201 when it creates, 200 when it changes; a field
left out keeps its value; 400 for an invalid name, a missing description, an unknown
tool group, `maxIterations` outside 1..80 or a model the providers do not know),
`DELETE /api/agents/:name`, `POST /api/sessions/:id/subagents/:child/stop`,
`GET /api/sessions?parent=<id>`. S43 adds the routes of the background shell tasks (`work-windows.md` section 3, `api.md` section 8): the list of a session, the tail of an output and the stop.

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
  model, tool groups as chips, max iterations, prompt), max concurrent, Delete. Above the list (section 2a): the worker model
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
