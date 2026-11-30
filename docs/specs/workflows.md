# Workers and workflows: runs, the loop and the board

Status: v0.0.3, stages W1 (the engine), W2 (tools, API, communication), W3 (the board) and W4 (a step may be a coding agent,
`coders.md` section 12) and W6 (Settings -> Workflows and schedules, section 12). Not built here: park and continue after a usage
limit and a worktree per task (W5).

A **workflow** is a saved recipe: which roles run in which order, with which worker and model, and where the owner must say
yes. A **run** is one execution of it on one job in one project. A **worker** is one agent doing one step: a
subagent of KAgent (`agents.md`), with any provider's model, or from W4 a coding agent (`coders.md`). The words are in `GLOSSARY.md`.

## 1. Names

- The sidebar entry is **Runs** (view id `runs`), and it is **the board** of the glossary. "Work" is already the name of the work
  panel of `work-windows.md` (the agents, plan and progress of one conversation, and the widget's sheet "Work"), so the new view
  does not use it. The board reuses the components of the work panel (`components/work/*`) for a run's workers.
- A run's **task** is one unit of work the planner returned. Each task is also a **ticket** (`tickets.md` section 9, section 7 here): the
  word "task" alone still means a scheduled task (`automations.md`).
- Run ids are `run_<8 hex>`; task ids are the planner's (`M.1`, `T2`).

## 2. A definition

Files: `<config>/workflows/<name>.yaml`; the shipped ones are built into the daemon (`workflows/` in the source tree) and are
read-only; a file in the config folder cannot use a shipped name. The agent cannot write these files (no tool does): they decide
what runs unattended. Only a subset of YAML is read (`crates/kagent-core/src/workflow/yaml.rs`: block maps and lists, flow
`{a: b}` and `[a, b]`, plain, single and double quoted scalars, comments; no anchors, no tags, no `|` or `>` blocks); anything else
is refused with its line number.

```yaml
name: plan-implement-review
description: A strong model plans, a worker implements each task, another reviews.
steps:
  - id: plan
    role: planner
    worker: {kind: subagent, profile: planner}
    model: "anthropic::claude-opus-4-1"     # optional: a model ref; else the profile's, else the chat model
    gate: owner                             # the owner approves the plan before any implementer starts
  - id: build
    role: implementer
    for_each: task
    worker: {kind: subagent, profile: implementer}
    parallel: 1
  - id: review
    role: reviewer
    for_each: task
    worker: {kind: subagent, profile: reviewer}
    on_changes: {back_to: build, max_rounds: 3, then: owner}
  - id: wrap
    role: orchestrator
    do: summary
```

Types are `deny_unknown_fields`; an error names the field and the step ("steps[1].parallel: 1 to 8, not 12").

- `name` (`^[a-z0-9][a-z0-9-]{0,63}$`, equal to the file name), `description` (1..300), `steps` (1..8).
- A step: `id` (same pattern as a name, unique), `role` (`planner`, `implementer`, `reviewer`, `orchestrator`), `worker`
  (`{kind: subagent, profile: <name>}` or `{kind: coder, profile: <coder profile>}`; required for the three worker roles, absent
  for `orchestrator`), `model` (a ref
  `<providerId>::<modelId>`), `gate` (`owner`; planner only), `for_each` (`task`; implementer and reviewer only), `parallel`
  (1..8, implementer only, default 1), `on_changes` (reviewer only: `back_to` an earlier implementer step, `max_rounds` 1..5,
  `then: owner`), `do` (`summary`; orchestrator only). `output` and `isolation` are accepted for the plan's sake as `plan` and
  `none` only (`isolation: worktree` is refused: "worktrees are not built yet").
- The shapes that make sense: at most one step per role; the order is planner, implementer, reviewer, orchestrator. A
  reviewer needs `on_changes` when an implementer exists; a reviewer without an implementer reviews the working tree once
  (`review-only`). An implementer without `for_each` is refused. A planner without an implementer is `plan-only`.
- A reviewer equal to the implementer (same profile and same model) is refused: "a review by the same model is not a review".
- Profiles are those of `agents.md` plus the three role profiles (section 3.1) for `kind: subagent`, and the coder profiles
  (`coders.md` section 3: `claude-plan`, `claude-edit`, `agy-*`, `opencode-*`) for `kind: coder`. An unknown profile is refused on
  load. A coder profile that skips the tool's checks is refused in a workflow, and a planner or reviewer step needs a `plan` profile.
  Whether the tool is installed is not a property of the file: a run whose coder tool is not installed or not supported is refused
  when it starts, with the install link (`coders.md` section 12).
- Shipped: `plan-implement-review`, `implement-review` (no planner: the job is the one task), `plan-only` (ends at the approved
  plan), `review-only` (a reviewer reads the working tree against the last commit and reports), and from W4
  `implement-review-coder` (Claude Code is the implementer with `claude-edit`, a subagent reviews it).

## 3. The run

### 3.1 Roles

| Role | Profile (built in) | May change files | Gives back |
|---|---|---|---|
| planner | `planner`: read-only, 40 iterations | no (enforced at execution, as `explore`) | the plan (3.2) |
| implementer | `implementer`: every enabled group, 60 iterations | yes | a report: what changed, how it was checked, what is left |
| reviewer | `reviewer`: read-only, 40 iterations | no (enforced) | the verdict (3.3) |

The three profiles are built into the engine (not in `<config>/agents`); a file of `<config>/agents` with the same name takes
precedence. A reviewer is made read-only whatever its profile says. An implementer never decides that its task is done: only
the reviewer's `pass`, or the owner, does.

### 3.2 The plan

The planner's last message must hold one fenced `json` block:

```json
{"summary": "...", "tasks": [
  {"id": "M.1", "title": "Service core", "ticket": "CYB-9868", "description": "...",
   "done_when": ["..."], "depends_on": [], "files": ["src/..."]}
]}
```

- 1..30 tasks. `id` 1..20 characters of `A-Za-z0-9._-`, unique. `title` 1..200. `description` at most 8000. `done_when` 1..8
  lines of 1..300. `depends_on` ids of other tasks, no cycle. `files` at most 30 paths. `ticket` (optional) at most 40
  characters: a key of an outside tracker, shown next to the task. `doneWhen` and `dependsOn` are accepted too. Fields that are
  not listed are ignored (a model's plan is not a config file).
- The last block of the message wins. A malformed plan (no block, invalid JSON, a rule above) is sent back **once** to the same
  planner session with every problem listed (the parser's own text, quoted); a second malformed plan fails the
  run: state `failed`, reason `the planner did not return a valid plan: <first problem>`.

#### The output contract (v0.0.3, 2026-11-29)

A small local model (`qwen2.5:7b-instruct`) gave a usable first answer in about 1 run of 3. Measured over 10 gated runs the plan itself
was valid whenever the model wrote one; what failed was the planner calling `ask` instead of planning (3 of 10, up to 66 calls of it in
one answer, a run of 60 s) and, in 5 of 10, an answer that was only a tool call before the plan. The contract, in the order of what
fixes a cause:

1. **A shorter brief with one worked example.** The planner's brief shows one complete plan of two tasks, marked "an example of the
   form only", and says: decide from what you read and write assumptions into the descriptions; ask the owner only when the job
   cannot be planned at all, one question once.
2. **A tolerant reader** (`plan::json_block`): the JSON is the last fenced block marked `json` in any case, else the last fenced block
   that is an object, else, with no fence, the last balanced `{...}` of the message (strings and escapes respected). So a fence
   without a language, a fence never closed, a sentence before or after the object, or no fence at all are read. Nothing inside is
   repaired or defaulted: cut-off JSON, a wrong shape, an empty `tasks`, a duplicate id, a missing `done_when`, a dependency on
   nothing, a cycle are refused with the list of problems, with or without a fence.
3. **One repair request** when the first answer is refused (the pass above). It quotes the parser's problems, asks for the plan only
   as one JSON object, and is held to the plan's JSON schema (`plan::schema()`) with **no tools declared**: a provider that is held to
   a schema cannot also call tools (measured: with both, the model skips the tool calls and writes a plan at once), so only this pass
   is constrained and the planner's first turn, which reads the project, is free. The hold is lifted when the pass ends.
4. **Constrained output per provider format**, sent as `ModelOptions.response_schema` (never read from or written to a file):
   Ollama (`/api/chat`) gets `format: <schema>`; an OpenAI-compatible model (chat completions `response_format`
   `{"type":"json_schema","json_schema":{"name":"answer","schema":...}}`, responses `text.format`) gets it **only when its config says
   `supportsJsonSchema: true`** (model config, default false, `config.md` model fields: the model answers to a JSON schema as `response_format`); Anthropic and Gemini bodies are not changed (no
   field is sent that a provider might refuse). The schema asks for `summary` and `tasks` (1 to 30; each with `id`, `title`,
   `description`, `done_when` 1 to 8, `depends_on`, `files`); what a schema cannot say (unique ids, no cycle, line lengths) stays with
   the parser, which still checks the constrained answer.
5. **The questions of a planner are bounded** (`mailbox.rs`): the same question twice in a run is refused ("you asked this already",
   with the answer when there is one), a second question while one is open is refused ("one question at a time"), and a planner that
   asked 3 questions in the run is told to decide and write the plan. A refused question is not recorded and does not reach the owner.

The repair request is one more model request of the planner's session (it shows in the usage counters like any request). Tests:
`plan.rs` (every accepted variation, every refusal, the schema), `adapters/schema_tests.rs` (the body of each provider format), the
workflow suite (a refused answer is repaired once with the schema and no tools; an answer with a trailing sentence needs no repair;
the planner is free again after the pass; the question limits), and the gated planner test, which prints each answer.
- Without a planner step the plan is one task: id `T1`, title the first line of the goal, description the goal, `done_when`
  ["the goal is met"].
- The plan is saved as `<data>/runs/<runId>/plan.json` and as `plan.md` beside it.

### 3.3 The loop of one task

1. `waiting` until every task it depends on is `done` (a task whose dependency is `failed`, `dropped` or `blocked` becomes
   `blocked`). Tasks whose `files` overlap never run at the same time.
2. `implementing` (round 1): a new worker gets the goal, the task with its `done_when`, the reports of the tasks it depends on
   and the rules of its role. It ends with its report.
3. `in_review`: a new reviewer gets the task, the implementer's report and the diff of the task's files against the last
   commit (`git diff HEAD -- <files>`; without git, "no git diff: read the files"). It returns:
   `{"verdict": "pass" | "changes", "findings": [{"severity": "must" | "should", "file", "line", "what", "why"}]}` in a fenced
   `json` block. `changes` needs at least one `must`; `pass` has none. A malformed verdict is sent back once to the same
   reviewer; a second one fails the task (`the reviewer did not return a valid verdict`).
4. `pass`: `done`. Without an implementer step (`review-only`) a `changes` verdict also ends the task `done`: the review is the
   product, and the run's report lists the `must` findings. With one, `changes`: only the `must` findings go back; the `should` ones are listed in the run's report. The **same
   implementer session** is continued with them (`changes`, round 2, ...), then reviewed again by a new reviewer.
5. After round `max_rounds` (default and shipped: 3) with `changes` still: `needs_owner`, with both sides' last words. The owner
   picks `more_round` (one more round, the limit of this task is raised by one), `accept` (done as it is, marked accepted) or
   `drop` (`dropped`; its dependents are `blocked`).
6. A worker that fails (its turn ends in error, is cancelled by something else than a stop, or gives no report): the task is
   `failed` with the error; its dependents are `blocked`; other tasks go on.

States. Run: `planning`, `awaiting_approval`, `working`, `paused`, `done`, `stopped`, `failed` (`parked`, W5, is reserved).
Task: `waiting`, `blocked`, `implementing`, `in_review`, `changes` (with `round`), `needs_owner`, `done`, `dropped`, `failed`,
`stopped`. A run ends `done` when every task is `done` or `dropped` and at least one is `done`; `failed` when a task failed or is
blocked; `stopped` by the owner. The run's report (the `summary` step, written by the engine, no model) lists the tasks, the
rounds, the `should` findings and the changed files.

### 3.4 Gates, approval, limits

- `gate: owner` on the planner: the run waits in `awaiting_approval`. The owner approves, rejects with a reason (the planner
  gets the reason in its session and returns a new plan; at most 3 rejections, then the run is `stopped` with "plan rejected
  three times"), or edits the tasks (title, order, remove) before approving. Nothing is skipped: without `gate: owner` in the
  definition the plan is taken as it is (the shipped definitions with a planner have the gate). A removed task that another
  task depends on is refused. By voice the summary and the titles are spoken (the card is `speak`ed as the plan card is).
- Workers of one run never exceed `parallel` of the implementer step, and all workers count against
  `subagents.maxConcurrent` (more are queued by `agents.md`). At most `workflows.maxRuns` runs are active (`planning`,
  `awaiting_approval`, `working`) at once, default 2, 1..4.
- Pause (owner): the workers are cancelled, the tasks stay in the state they were in, the run is `paused`; Continue starts the
  stage of each interrupted task again with a new worker (the prompt says that files may already be changed). A task that was in
  `changes` gets the findings in its new worker's prompt. A paused run takes no decision about a task.

### 3.5 Storage and restart

`<data>/runs/<runId>/run.json` (mode 0600, written atomically: a temporary file in the folder, then rename), `plan.json`,
`plan.md`, `messages/<id>.txt` for long messages. The run holds a copy of its definition. At daemon start every run in a
non-final state is read: `planning` and `working` become `paused` with the reason "the daemon restarted" (never continued by
itself; Continue does it, as above); `awaiting_approval` stays (nothing was running), and so does a task that `needs_owner` inside a paused run (the owner decides after
Continue); final states stay. A file
that cannot be read is skipped with a warning and left on disk.

## 4. Communication

### 4.1 Worker to orchestrator

Two tools, offered only to a worker of a run and refused at execution everywhere else ("report_progress is for a worker of a
workflow run"):

- `report_progress {steps: [{title, status}]}`: its own step list (`pending`, `in_progress`, `completed`; at most 20, titles
  at most 120), shown under its task on the board.
- `ask {question, options?, blocking?}`: `blocking: true` (default): the call waits for the answer, which is its result (up to
  30 minutes, then "no answer came: go on with your best guess and say so"); `blocking: false`: it returns at once and the
  answer arrives later as a message of the mailbox. Questions are at most 1000 characters, at most 6 options.

The planner has no task, so it is not declared `report_progress` and a call of it is refused ("the planner has no task to
report progress on: write the plan"); it keeps `ask`. Every worker's single model answer is limited to 2048 tokens for a
read-only role (planner, reviewer) and 8192 for the implementer, and a worker's model request that does not end in 300 s
fails the worker with that reason (`the model did not answer in 300 s`). A small model once wrote 15060 tokens of repeated
calls in one answer (324 s) with no limit.

### 4.2 Who answers

A question is stored on the run (`questions`) and the task shows "asks". If the run was started from a conversation, that
session is told "[question from implementer M.2 in run run_x] ..." (a stored message that starts its turn when it is idle
at the chat, `agents.md` section 3) and the Brain answers with `workflow_answer {run, question, text}`, or hands it to the owner
with `ask_owner: true`. If no answer comes within 2 minutes, or the run was started from the board, the question is
**escalated**: a card on the run (the board shows it, `Answer`), a notice (`notices.md`, key `run:<id>:question`) and the
questions list in `GET /api/runs/:id`. The owner answers with `POST /api/runs/:id/questions/:qid/answer`.

### 4.3 The mailbox

One mailbox per worker, kept in the run (`messages`):

- Every message has an id; a repeat with the same id is the same message (nothing is added).
- A message to a worker waits until the worker is running, and then is queued into its session as one message
  `[from orchestrator] <text>` (read at its next model request, as steering is). At most 8 waiting per worker, 12 KB in all; a
  text over 1500 characters is written to `messages/<id>.txt` and the message names the file.
- Coworker text is never the owner's: the prefix is added by the engine, and a text that starts with `[from ` or `[owner]` is
  refused. It reaches no approval.
- Receipts: `queued`, `delivered`, `expired` (30 minutes without a running moment). They are in `run.json` and on the board.
- The owner types to any worker from the board: that is steering (`steering.md`), not the mailbox.

## 5. Tools (group `agent`; `tools.md` section 31)

| Tool | For | Asks |
|---|---|---|
| `workflow_run {workflow, goal, project?, ticket?}` | the Brain | mutating, `always_ask`: the summary names the workflow, the project and the workers; asked out loud from voice |
| `workflow_status {run?}` | the Brain | no (read-only) |
| `workflow_stop {run}` | the Brain | mutating, `always_ask` |
| `workflow_answer {run, question, text?, ask_owner?}` | the Brain | no (it answers a worker, it approves nothing) |
| `report_progress`, `ask` | a worker | no |

The project is the calling session's folder; `project` is accepted only as one of the known projects (the projects list of
`sidebar.md`). The API takes any folder that the attach check of `sidebar.md` section 3 accepts. A subagent (and so a
worker) has none of the four `workflow_*` tools (the depth rule of `agents.md`). The system prompt has one working rule
(`WORKFLOW_RULE`) while `workflow_run` is offered.

## 6. API and events (`api.md` section 13)

`GET /api/workflows`, `GET|POST /api/runs`, `GET /api/runs/:id`, `POST /api/runs/:id/{stop,pause,continue,plan}`,
`POST /api/runs/:id/tasks/:task/decision`, `GET /api/runs/:id/tasks/:task/diff` (the working tree against the last commit, only
the files the task's worker changed; the board's Changes tab), `POST /api/runs/:id/questions/:qid/answer`. `POST /api/runs` takes
`{workflow, project, goal, ticket?, models?, session?}`: `models` maps a role word to a model ref for this run, `session` is the
conversation that answers the workers' questions. Event `runUpdated`
`{runId, project, state, done, total}` after every change of a run or a task; a window reads the run again. No answer holds a
secret: the API token and provider keys are not part of a run, and worker text passes the daemon's redactor (`token-guard.md`).

## 7. Tickets

A run is a ticket, and each of its tasks is a ticket with `parent` = the run's ticket (`tickets.md` section 9). When the run
starts, the engine creates the run's ticket (title: the first line of the goal; or uses the key the owner gave). Each task becomes a ticket when the plan is
approved. Task state to ticket state: `waiting`, `blocked` -> `todo`; `implementing`, `changes` -> `in_progress`; `in_review`,
`needs_owner` -> `in_review`; `done` -> `done`; `dropped` -> `dropped`; `failed` and `stopped` -> `backlog` with a note that says
why ("the run was stopped before this task was done"; "failed: <error>"), and the label `stopped` for a stopped one. The ticket
of a run follows the run (`working` -> `in_progress`, `done` -> `done`, `failed` and `stopped` -> `backlog` with the note).
History entries say `by: agent`; the run's ticket gets a note with the run id.

## 8. The board (`web/src/views/runs/`)

- Left: projects (the folders runs belong to), under each its runs (title: the goal's first line, a status dot), under a run
  its tasks in plan order (id, title, ticket key, status dot). Dot colours: grey waiting or blocked, blue (spinning) working,
  amber needs the owner, green done, red failed, a hollow dot for stopped and dropped; the status is also in the label for
  screen readers, never by colour alone.
- Centre: the run, in tabs: **Overview** (goal, the plan's summary, the steps as a strip with the active one marked, the
  report when done, Stop, Pause or Continue), **Plan** (the table of tasks: status, round, worker, ticket; the approval card
  while `awaiting_approval` with Approve, Reject with a reason and edit of titles and order; the decision buttons for a task
  that needs the owner; the questions with an answer field), and one tab per opened worker (the work panel's worker pane:
  transcript, steering composer) and, per task, **Changes** (`DiffView` of the task's files).
- Right: **Progress** (the selected worker's own steps, or the run's tasks, as a checklist; done ones struck through, the
  active one with an arrow) and **Agents** ("1 running" with its task and "Running for 12m 9s"; "Ended (n)" opens the list:
  name, state, first line of the report, age).
- **New run**: pick a workflow (its description and workers shown), a project (the open conversation's by default), type the
  goal, optional ticket key; Start posts `POST /api/runs`.
- The worker card of a **coder** (right panel and worker tab) shows its tool, its current action, the files it touched (changed ones
  marked) and the tail of its messages, read from its stream (`ChildView.lastAction`, `files`, `tail`); Stop works; the message
  box is disabled with the reason of `coders.md` section 13 (see and Stop work on a coder, tell and interrupt do not).
- A click on a task opens its worker tab (the steering pane of `steering.md`: transcript, what it is doing, the message box); the
  worker list on the right opens them too. The plan approval is a card on the Plan tab and the run opens on that tab while it waits.
- Keyboard: every list item is a button or a link in tab order, arrow keys move in the tree, Enter opens, Escape closes a
  dialog; icon buttons have labels; both themes; at 700 px the three columns become one with a back button.

## 9. Files

`crates/kagent-core/src/workflow/{mod, yaml, definition, emit, shipped, model, plan, verdict, prompts, roles, store, git, report,
engine, control, drive, task, worker, mailbox}.rs` (W4 adds the coder branch to `worker.rs`), `crates/kagent-core/src/tools/workflow.rs`, `workflows/*.yaml` (shipped),
`crates/kagentd/src/runs/{mod, settings, http, tickets, tests}.rs`, `web/src/views/runs/`, `scripts/test-runs-web.py`. W6 adds `runs/{defs, schedule}.rs`
(and their tests), `tasks/runner/workflow.rs`, `tasks/store/workflow.rs`, `web/src/settings/workflows/`, `web/src/settings/sections/Workflows.tsx` and `scripts/test-workflows-web.py`.

## 10. Tests

Scripted model (no network): the definition and plan parsers, each path of 3.3 (approve at round 1; changes then approved; three
rounds then each owner choice; a worker that fails; a worker that asks; stop in each state; restart in each state), the
parallel limit, the mailbox, the tools' refusals outside a worker, the ticket sync, the API functions; the headless suite
`scripts/test-runs-web.py`; a gated test (`KAGENT_IT=1`, Ollama `qwen2.5:7b-instruct`) that runs `plan-only` on a trivial goal.

## 11. The brief of a worker (v0.0.3)

The planner, the implementer and the reviewer are briefed with the same template as `agent_run` (`prompts.rs` through `Brief`):
the task's `done_when` lines are "what done means"; a task with none fails its worker with the refusal text. The implementer (a
subagent or a coder step) returns the four parts; the reviewer is told them, `Verified: not stated` included. The planner and the
reviewer keep their JSON as "what to return". See `agent-loop.md` F.

## 12. Settings -> Workflows and schedules (W6, v0.0.3)

The owner sees the definitions (shipped and his own), duplicates a shipped one, edits his own with a form, and attaches a schedule that
starts a run. Page id `workflows` (group Agent capabilities, after Coding agents); `web/src/settings/workflows/`.

### 12.1 Who writes a definition (security work)

A definition decides what runs unattended and with which tools, so **only the owner writes one**:

- The routes of 12.3 take the owner's token. An agent token reaches `/api/agent/*` only, which has no route for definitions or schedules, and
  the tools `tasks`, `workflow_run`, `workflow_status`, `workflow_stop`, `workflow_answer` are on its never list (`agent-integration.md`
  section 6). The `settings` tool cannot reach them: definitions are files, not settings. MCP (`kagentd mcp`) is the same routes.
- `<config>/workflows/` is protected like `<config>/agents/` (`hooks.md` section 5): the file tools and a shell line that changes a file
  there need a card in every mode, never remembered. So a chat turn cannot write a definition in the folder either.
- The `tasks` tool (the agent's) cannot add a task of kind `workflow` ("kind must be agent or remind"), and of an existing one it can only
  list, show the history, pause and cancel; update, resume, run, done and delete are refused with "a workflow schedule is changed by the owner on
  Settings -> Workflows". The agent may still **start** a run of an existing definition with `workflow_run` (unchanged: it asks the owner).
- A file edited on disk into something invalid is never run: `catalog` leaves it out, `GET /api/workflows` lists it under `invalid` with the
  reason, the page shows it in a banner, and `POST /api/runs` answers "no workflow '<name>'". A scheduled run of it says so (12.5).
- The text fields of a definition (`description`, step ids, model refs) reach a model as part of a worker's brief. They are the owner's own
  text. What is imported or duplicated from elsewhere is only data in the form until he presses Save; nothing in the form runs.

### 12.2 Names and files

- A definition's name is the existing `^[a-z0-9][a-z0-9-]{0,63}$`: no separator, no dot, no way to climb, at most 64. Every route checks the
  name before it builds a path ("name: lower case letters, digits and hyphens, at most 64"); a path is only ever `<config>/workflows/<name>.yaml`.
- A shipped name cannot be created or written ("a shipped workflow has this name"); a write to one answers 409.
- A write emits the YAML subset (`workflow/emit.rs`: the engine's own types, keys in the order of section 2), checks it by reading the text back
  through `Definition::parse` and comparing it with the body, then writes it atomically (a temporary file in the folder, rename, mode 0600).
  An emitter that does not round-trip is a bug that answers 500 and writes nothing.
- A body is at most 64 KB.

### 12.3 API (`api.md` section 13)

| Method path | Meaning |
|---|---|
| GET `/api/workflows` | as before, with each step in full (`forEach`, `parallel`, `onChanges`, `do`), `schedule` (a summary or null) and `workers` (`subagent`: names; `coder`: `{name, mode}`) for the form |
| GET `/api/workflows/:name` | `{name, shipped, definition, yaml, schedule}`; 404 |
| POST `/api/workflows` | `{definition}`: creates an own one; 201; 409 when the name is taken or shipped |
| PUT `/api/workflows/:name` | `{definition}`: replaces an own one; the name cannot change (400: duplicate it and delete the old one); 409 for a shipped one |
| POST `/api/workflows/:name/duplicate` | `{name?}`: an own copy of a shipped or own one; without a name `<name>-copy`, then `-copy-2` ...; 201 |
| DELETE `/api/workflows/:name` | own only (409 for a shipped one: "shipped workflows are read-only: duplicate it to change it"); its schedule goes with it; runs that started from it keep their copy |
| GET, PUT, DELETE `/api/workflows/:name/schedule` | 12.4 |

Every write is checked by the engine's validator (`Definition::check`, with the profiles that exist now) and answers 400 with its sentence
("steps[2].on_changes.max_rounds: 1 to 5, not 9"); a body that is not the definition's shape answers 400 with serde's sentence.

### 12.4 The schedule (a task of kind `workflow`)

One schedule per definition, stored in the tasks module (`automations.md`) so it shows on the Tasks page and can be switched off there.

- The task: id `task_wf_<name>`, kind `workflow`, title `Workflow: <name>`, `what` the goal, `workflow {name, project}`, `schedule` in words or cron
  (the same parser), `enabled`. It is not an agent task: no model turn, it does not count against `tasks.maxConcurrent`; `onApproval`, `session`
  and `timeoutMin` do not apply.
- `PUT {schedule, goal, project, enabled?}`: `schedule` required (a to-do makes no sense here), `goal` 1..8000 characters, `project` a folder the
  attach check accepts (`sidebar.md` section 3). The definition must exist and be valid. 201 the first time, 200 after. `GET` answers
  `{schedule: null}` or `{schedule: {id, enabled, scheduleText, goal, project, nextRun, runs: [{at, status, result, runId, runState}]}}`
  with the last 5 runs; `runState` is the run's state now (a link to the run on the Runs view). `DELETE` removes it. On the Tasks page a
  `workflow` task changes only its switch (as a built-in does), can be deleted and run now.
- A run of the schedule: at its time the runner calls the engine's `start_run` with the definition then on disk, the goal and the folder, and
  the run is tagged with the task id (`Run.schedule`). Its result is `started run_xxxxxxxx`. It waits for nothing: the run goes on by itself
  like a run started from the board (the owner approves a plan at the gate, a question is escalated). No conversation is needed
  (`origin_session` empty).
- **A previous run of the same schedule still going** (a run of this schedule that is not final: planning, awaiting approval, working, paused):
  the new one is **not started**; the task's run is recorded `ok` with the result `skipped: run_xxxxxxxx of this schedule is still going`.
- **A definition that was deleted or became invalid**: nothing starts; the run is recorded `failed` with `the workflow '<name>' is not usable:
  <reason>` (or "was deleted"). The page shows the reason on the card.
- Other refusals (`workflows.maxRuns` runs active, a folder that is gone, a coder tool that is not installed) are the engine's own sentences,
  recorded as `failed`.
- Limits for unattended work: the workers of a run are subagents and coders, so a scheduled run is under the same limits as any run:
  `subagents.maxConcurrent`, `workflows.maxRuns`, and the **reserve** of `routes.md` section 6.2 (their calls are unattended work). Approvals
  follow the permission mode and, as for any run, nothing is approved on the owner's behalf.
- **Stop all** (tray, the API, the voice command) stops a scheduled run exactly as any run: its workers are cancelled. The task itself is
  never running for longer than the start.

### 12.5 The page

- List on the left (shipped first, then own, then a banner for each invalid file with its reason), a badge `Shipped` or `Yours`, a dot when a
  schedule is on. Detail on the right: name, description, the steps as a table (id, role, worker, model, gates), then **Duplicate**; for an own
  one **Edit** and **Delete** (a confirm that names the schedule when there is one). Below 700 px the detail replaces the list with a back button.
- **The form** (own definitions; a duplicate opens in it): name (only when new), description; the steps as an ordered list, each a card with
  id, role, **worker** (a select of the subagent profiles and, when the role may use one, the coding agent profiles; a profile that does not exist
  is shown as missing), model (optional, a model ref chosen with the model chooser), and the fields of its role: planner `gate: owner` (a
  switch "You approve the plan"); implementer `parallel` 1..8; reviewer `back to` (a select of the earlier implementers), `max rounds` 1..5
  (the review loop limit), then the owner decides; orchestrator none. Buttons per step: up, down, remove; **Add step** offers the roles that
  are not used yet. Save is sent to the daemon, which validates; its sentence is shown under the field it names (`steps[1].parallel` is the
  second card's field) and, when it names none, above the form. Nothing is saved on the page's own guess: the daemon's validator decides.
- **Schedule card** (any definition, shipped ones too): a switch, the schedule in words with the next time, the goal, the folder, Save and Remove,
  the last runs with their state and a link each (`#view=runs&run=<id>`), and the reason when the definition is gone or invalid.
- Empty, loading and error states; keyboard (every control a button, select or input, Escape closes a confirm); both themes; works at 700 px.

### 12.6 Tests

Core: the emitter round-trips every shipped definition and a hostile text (quotes, colons, hashes, leading dashes, brackets, long text) and the
validator accepts what it emits. Daemon: the routes and their sentences, names such as `../x`, `a/b`, `.`, `..`, `a.b`, 65 characters, an empty one;
shipped read-only (409); duplicate names; a file edited invalid on disk; the protected folder (file tool and shell); the `tasks` tool and
the agent routes and MCP refuse everything of 12.1; the schedule's start, skip, missing, invalid and maxRuns paths, and that a started run can
be stopped. Web: `scripts/test-workflows-web.py` (dark, light, 700 px); the Tasks suite shows the new kind.
