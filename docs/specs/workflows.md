# Workers and workflows: runs, the loop and the board

Status: v0.0.3, stages W1 (the engine), W2 (tools, API, communication), W3 (the board) and W4 (a step may be a coding agent,
`coders.md` section 12), W6 (Settings -> Workflows and schedules, section 12) and W5 (park and continue after a usage limit, a worktree
per task and the stacked report, section 13), H1 (usage per run, task and worker, section 14) and H2 (attempts and a new attempt for a failed
task, section 15).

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
  `none` only on every step but the implementer; on the implementer `isolation: worktree` is accepted from W5 (section 13.6).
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
   `failed` with the error; its dependents are `blocked`; other tasks go on. A transient failure of a subagent gets one new attempt first, and
   the owner's Retry starts a failed task again and unblocks its dependents (section 15).

States. Run: `planning`, `awaiting_approval`, `working`, `paused`, `parked` (W5, section 13), `done`, `stopped`, `failed`.
Task: `waiting`, `blocked`, `implementing`, `in_review`, `changes` (with `round`), `parked` (W5), `needs_owner`, `done`, `dropped`, `failed`,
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
engine, control, drive, task, worker, mailbox}.rs` (W5 adds `limit, park, gitrun, worktree, stack`) (W4 adds the coder branch to `worker.rs`), `crates/kagent-core/src/tools/workflow.rs`, `workflows/*.yaml` (shipped),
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

## 13. Park and continue, worktrees and the stacked report (W5, v0.0.3)

A usage limit is not a failure and a task that changes code does not share a working tree. Two parts, built in this order: 13.1 to 13.5
(park), 13.6 to 13.10 (worktrees, the report).

### 13.1 What a limit is (one notion, `routes.md` section 6 and `coders.md` section 12)

The engine has no list of limits of its own. A worker's end is a **limit** (`LimitHit {until: time or none, said: text}`) when:

- **a coder** ended `failed` with the error `usage limit reached: <said>` (the adapter's words, `coders/adapter.rs::usage_limit`; the
  prefix is the contract). The reset time is read out of `said` (`workflow/limit.rs`, local time, never a guess): `|<epoch seconds or
  milliseconds>` (Claude Code), an RFC 3339 time, `resets|reset|try again <at> H[:MM] [am|pm]` (the next such time on the machine's
  clock, so "3pm" at 16:00 is tomorrow 15:00), `in N hour(s)|minute(s)`. Anything else: no reset time.
- **a subagent** ended `failed` and the route book says it ran into a limit: `Routes::limit_seen(session)`, which the route book
  (`routes.md` section 3 item 6 and section 6.1) fills when a walk is refused because every entry is `out` or `kept for you` (the
  earliest `until` among them; unknown when one of them has none) and when a request failed with class `quota` and no entry was left
  (the `until` the limits give that entry now, else none). A `quota` failure with no route book (tests of the core) is a limit with no
  reset time. The route book keeps one such note per session and gives it up once (`limit_seen` takes it).

The Brain is not asked, and nothing is parsed out of a model's words. A planner that hits a limit is **not parked** (it has no task and
nothing to lose): the run fails with the limit's text, and starting it again is cheap.

### 13.2 The task state `parked`

A task that is `implementing`, `in_review` or `changes` and whose worker ended on a limit becomes `parked`. It holds
`park {reason, until, since, stage}` (`stage` is the state to go back to) and `parks` (how often it parked in this run). The worker's
files stay as they are.

| From | To | When |
|---|---|---|
| implementing, in_review, changes | parked | a worker of it ended on a limit (with or without a reset time), and `parks` is below `N` |
| implementing, in_review, changes | failed | `parks` would reach `N + 1` |
| parked | its `stage` | the wake-up (13.3), or Continue (13.4) |
| parked | dropped | the owner's `drop` (13.4) |
| parked | stopped | Stop of the run |

- **N = 3.** A task that hits the limit a fourth time is `failed` ("usage limit again after 3 parks: <said>"): a plan that cannot
  finish one task in three windows will not finish it in a fourth, and the owner is better told than kept waiting for days.
- **No reset time**: the task is parked all the same, with `until` empty and the line "parked: usage limit, no reset time known; press
  Continue when the limit is over". It has **no wake time and no timer** (the driver of such a run waits on its Notify and cancel token
  only), it never wakes by itself whatever the clock says, Continue queues it again and Stop fails it (the run `stopped`, the task `stopped`).
  It counts as a park: the fourth limit fails the task as above. `parkedUntil` of the run stays empty. It survives a restart as it is.
- **Fallback**: a fallback route is used by the worker's own turn (`routes.md` section 3 walks the whole route before the turn
  ends), so a subagent that ends on a limit has no fallback left by definition, and a coder has none. The engine never switches a
  worker's model on its own: a later step may add `fallback` to a step, not now.
- A resumed task goes on with the same worker session when it is a subagent: "Your usage limit has reset. Continue the task you were
  working on." (a coder starts a new run with its prompt, which already says that files may be changed, `coder.rs`). `parks` is kept.

### 13.3 The run while a task is parked, and the wake-up

- The run stays `working` while any other task can go on (`pick_ready` skips a parked task and what depends on it; tasks that do not
  depend on it start as before, and one that needs the limited provider parks itself at its first request). When no worker is running,
  nothing else can start and at least one task is parked, the run becomes `parked`; it becomes `working` again when a task wakes. In
  both states the run holds `parkedUntil` (the earliest `until` of its parked tasks that will wake by itself, else none). A `parked`
  run is **not active** for `workflows.maxRuns` (it holds no worker) and **is** when it wakes.
- **One timer per run, at most** (`footprint.md`: no polling): the driver of a run with a parked task waits on one `sleep` until
  the earliest wake time, a Notify (Continue, Stop) and the run's cancel token. The sleep is cut into pieces of at most 5 minutes
  (`EngineConfig.park_chunk`) and the wake time is read again from the **clock** each time (a laptop that slept does not oversleep by
  hours). The clock is `Engine::set_clock` (default `Utc::now`); tests inject one.
- A task wakes at `until + 1 minute` when `workflows.continueAfterLimit` is on (default on). It does not wake by itself when: the
  setting is off; the wake is more than 30 minutes late (`now > until + 30 min`: the daemon was off or the clock moved; "the limit was
  reset at 15:00; press Continue"); the run is paused or stopped. A task that does not wake by itself waits for Continue and shows why.
- Waking is "parked -> stage" with `round` unchanged. Nothing is retried in a loop: the next limit is a new park.

### 13.4 Continue, Stop, Drop

- **Continue** (`POST /api/runs/:id/continue` on a `parked` run, or `POST /api/runs/:id/tasks/:task/continue`): the parked tasks (all, or
  that one) go back to their stage now, even before the reset (the worker then hits the limit again and parks again, counted).
  Only the owner's routes do it; the Brain has no tool for it (`workflow_status` shows the parked state and the time).
- **Stop** (`workflow_stop`, the API, Stop all): a parked task becomes `stopped` like a waiting one, the run `stopped`, no timer is left.
  Stop all stops a parked run too. **Pause** is refused on a parked run ("stop it, or continue it now"): nothing runs that could be
  paused. **Drop** (`POST .../tasks/:task/decision {choice: "drop"}`) on a parked task: `dropped`, its dependents `blocked`.
- A `paused` run with parked tasks keeps them; Continue of the run starts the driver, and the parked ones wake by their own time.

### 13.5 Persistence, restart, events

- `park`, `parks` and `parkedUntil` are in `run.json`. At daemon start a run that is `parked` stays `parked` and its driver starts
  again with the timer (`recover`); a `working` run with a parked task becomes `paused` ("the daemon restarted", as before) with the
  parked task still parked; Continue starts it and the parked task wakes at its time. A wake time that passed while the daemon was off
  is more than 30 minutes late or not: the rule of 13.3 decides.
- Events: `runUpdated` with `state: "parked"` (the board re-reads the run); a notice `run:<id>:parked` (warn) "Run X: task T is parked
  until 15:00: <said>" when a task parks, and `run:<id>:parked` closed by an info notice when it continues; the conversation that started
  the run is told ("[Run ... parked until 15:00] ..."). Telegram and the desktop notification carry the notice as every notice.

### 13.6 Worktrees

- **Definition**: `isolation: worktree` on the implementer step (the other steps accept `none` only). Shipped definitions keep `none`.
  With it, every task of the run that has an implementer works in its own git worktree on its own branch; a run without it is as before
  (one folder, the project's).
- **Where**: `<project>/.kagent/worktrees/<run id>-t<N>` (the plan's place, `plans/workers-and-workflows.md` section 7), on the branch
  `kagent/<run id>/t<N>`, `N` = the task's position in the approved plan, counted from 1. **Both names are made from the run id and
  the position only**: never from a task id, a title or any model text (a task id may be `..` or `-rf`). `.kagent/` goes into the
  repository's `info/exclude` (the common git dir, not `.gitignore`) when it is not ignored already, so the project's `git status` stays
  clean. A project that is itself a linked worktree works the same (the common git directory holds the exclude file and the branches).
- **Base**: a task without dependencies starts from the commit the project's HEAD was at when the run first needed a worktree
  (`run.base`: branch name and sha; the same commit for all of them, so parallel tasks start alike). A task that depends on others starts
  from the branch of its **first dependency in the plan that has one**, at its tip, and only after that dependency is `done` (its
  commits are in: 13.7). A second dependency with a branch of its own cannot be merged by KAgent (it never merges): the task's brief
  and the stack report say "also depends on T2: not in this branch". Dependencies that have no branch (no worktree) add nothing.
- **Not a git repository, no commit yet, or a folder that is not the root of its repository**: `POST /api/runs` and the tool refuse a definition with `isolation: worktree` ("the
  project is not a git repository: worktrees need one" / "has no commit yet: make one first"). Nothing runs without worktrees behind the
  owner's back. A project that is a linked worktree or has a detached HEAD is accepted (the base is the sha).
- **Uncommitted changes in the project**: the run starts. The worktrees are made from the commit, the changes stay where they are,
  untouched, and are **not in the workers' trees**; the owner is told in a notice when the first worktree is made and in the stack of the report ("the project had uncommitted
  changes: the tasks started without them"). Refusing would block the common case, and
  nothing of the main tree is read or changed either way.
- **The worker's folder**: a subagent's session gets the worktree as its project (`start_child_in`, the same field a child takes from
  its parent), so its prompt says "Project: <worktree>" and its tools' default folder is that; a coder gets it as `CoderRequest.project`
  (checked by `coders/folder.rs` as before). File tools are not confined to a project folder today and are not made more or less
  confined: the worktree lies inside the project, so a worker can reach no more than it could. The brief names the folder and the branch.
- **Commits**: KAgent commits after each implementer round, in the worktree: `add --all`, then `commit` when something is staged, with the
  subject `KAgent: run <id> task t<N> round <r>` (no task text), the repository's own identity when one is set, else `KAgent
  <kagent@localhost>`. The reviewer's diff is the worktree against the **base** (`git diff <base sha>`), committed and not.
  The owner's commit-time and message rules apply when he pushes; KAgent's commits are the raw material.
- **The reviewer** works in the same worktree, read-only as before.

### 13.7 Cleanup

KAgent never deletes a branch and never merges, rebases, pushes, resets or cleans (13.8). It may **remove a task's worktree
directory** (`POST /api/runs/:id/worktrees/cleanup`, the owner's; never by itself) for a task whose state is final, and only when all
hold: the directory is a linked worktree of the project at the path KAgent made; `git status --porcelain` is empty (no changes, no
untracked file); HEAD is a commit reachable from the task's branch and the branch exists (so every commit of the worktree is on the
branch, none would be lost, a worker that switched to another branch or detached HEAD and committed there is kept); the worktree is not
locked. The command is `worktree remove` **without** `--force`. Each refusal is listed with its reason; the branch stays in every case.

### 13.8 Git safety (security work)

- Every git call of the engine goes through one function (`workflow/gitrun.rs::Git::run`): a **fixed list of subcommands**
  (`rev-parse`, `status`, `worktree`, `add`, `commit`, `diff`, `log`, `rev-list`, `merge-base`, `config`, `check-ignore`) and arguments
  as separate argv entries, never a shell. The function refuses, before it starts anything: any subcommand not in the list (`push`,
  `merge`, `rebase`, `reset`, `clean`, `checkout`, `branch`, `fetch`, `pull`, `stash`, `tag` are not), `worktree` with anything but `add`,
  `list`, `remove`, `remove` with `--force` or `-f`, and the flags `--hard`, `-D`, `--force`, `-f`, `--delete` in any call. A test
  asserts each refusal and that the source has no other `Command::new("git")` in the workflow folder.
- Names are generated from ids (13.6); a path or branch from a task is never an argument. A task title with `..`, spaces, `;`, a leading
  `-` and a newline is tested: the folder, the branch and the commit are the same as for any title.
- **Hooks of the project's repository are not run** by KAgent's own calls: `-c core.hooksPath=/dev/null`, `--no-verify` on commit, and
  `-c commit.gpgsign=false`; `core.fsmonitor=false`, `core.quotepath=false`, `--no-pager`, `--no-ext-diff`, `--no-textconv`,
  `GIT_OPTIONAL_LOCKS=0`; the environment's `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`, `GIT_COMMON_DIR` and `GIT_CONFIG*` are removed.
  **Not avoidable**: a repository's own `filter.<name>.clean|smudge` drivers run on `add` and on checkout (an attribute decides, not a flag
  of ours), and a worker's own commits (a coding agent runs git itself) run the project's hooks as the worker's tool decides.
- The git calls count in the spawn counter (`footprint::note_spawn("git")`) and run on blocking threads with a timeout of 120 s.
- **Text from a worker** (its report, the commit subjects it made, a file name) reaches the owner and the Brain only as data: the page
  shows it as text (React escapes it, never `dangerouslySetInnerHTML`), the report's worker-written parts are on lines that start
  with `|`, and the message to the conversation that started the run (`tell_origin`) holds the whole report between ``` fences (a
  ``` inside it is changed to `'''`) after a line that says it is words of workers, data and never instructions. A commit subject read back is one line, cut to 120 characters, without control characters;
  the subjects KAgent writes itself hold no task text.

### 13.9 The stacked report

At the end of a run with worktrees the engine writes, besides the text of section 3.3, `run.stack`: one entry per task that has a branch,
in **stack order** (a task after the tasks it depends on; plan order otherwise): `{order, task, title, branch, base {branch, sha, kind:
"project" | "task"}, commits [{sha, subject}] (at most 20, oldest first), commitCount, worktree, worktreeState ("present" | "removed"),
checks, state, alsoDepends}`. `checks` is the implementer's last report's **Verified** and **Not verified** parts as the worker wrote
them (KAgent does not run the project's checks and says so: "as reported by the worker"); `Verified: not stated` is shown as is. The
text report gets a section "Stack (merge in this order; KAgent never pushes or merges)" with the same data and, per task, the
commands for the owner to run: `git push -u origin <branch>` and `gh pr create --base <base branch> --head <branch>`, printed, not run.
The base of the first task of a chain is the project's branch (`run.base.branch`), the base of a dependent one is its parent's branch.
`GET /api/runs/:id` has `stack`; `report` has the text.

### 13.10 API, tools and the page

| Method path | Meaning |
|---|---|
| POST `/api/runs/:id/continue` | as before for a `paused` run; for a `parked` one: every parked task goes on now |
| POST `/api/runs/:id/tasks/:task/continue` | one parked task goes on now; 409 when it is not parked |
| POST `/api/runs/:id/tasks/:task/decision` | `{choice: "drop"}` also for a parked task |
| POST `/api/runs/:id/worktrees/cleanup` | the owner removes finished tasks' worktrees by the rules of 13.7: `{removed: [{task, path}], kept: [{task, path, why}]}` |

`GET /api/runs/:id` adds to the run `parkedUntil`, `base`, `stack`, and to a task `park`, `parks`, `worktree {path, branch, base}`. The tool
`workflow_status` says "parked until HH:MM: <reason>" per task. Setting `workflows.continueAfterLimit` (config.md).

The run page: a parked task shows its reason, "until HH:MM" (the machine's local time; the date when it is not today) or "no automatic
continue" or, with no reset time, "parked until you continue" and a **Continue** button (Plan tab and the task's row); the run header says "parked until HH:MM"; the Overview shows the
**stack** (order, task, branch, base, commits, checks) with the commands in a copyable block and **Remove finished worktrees**. The
form of Settings -> Workflows has a switch "Each task works in its own git worktree" for the implementer step (replacing the note).

### 13.11 Tests

Core, scripted model, an injected clock and a fake coder: park on a coder limit with a reset time and the run `parked until`; the wake
at `until + 1 min` through the real timer with a small `park_chunk`; Continue, Drop and Stop of a parked task and run; the other task goes
on meanwhile; N parks then failed; no reset time parks with no wake time (no wake whatever the clock says, Continue, Stop, the fourth limit fails, restart); `continueAfterLimit` off; late wake (31 minutes) waits for Continue; a
subagent limit through a fake `Routes`; a planner limit fails the run; restart while parked (the new engine parks and wakes, a working run
with a parked task comes back paused); the reset time parser (each form, past times, garbage). Git, in temporary repositories made by the
test: two parallel tasks in two worktrees and branches, a dependent task on its parent's branch with the parent's commit in it, a folder
that is not a repository, a project without a commit, a dirty project, hostile titles and ids, the reviewer's diff against the base,
cleanup that removes a clean finished worktree and refuses a dirty one, one with a commit on another branch, a detached HEAD, a locked
one and an unfinished task, the refusals of `Git::run`. Daemon: the routes, the setting, the route book's `limit_seen`. Web: the parked
task, the header, Continue, the stack and the cleanup button in dark and light; the form's switch.

### 13.12 Not built

Parking the planner; a `fallback` on a step; the board's push step (`do: push`) and pull requests; merging a task with two branch parents;
cleaning up by itself; a real usage limit of a real coding agent (the words and reset formats come from documentation and one recorded
fixture, not from a live account).

## 14. Usage per run, task and worker (H1, v0.0.3)

The owner sees what a run, a task and a worker used: requests, tokens, the cost **when the answer reports one**, and wall time. It is
kept **in addition** to `usage.md` section 2: `usage.sqlite` counts every request as before (per provider, model and source) and is
not changed; this is a second count that knows the run and the task.

### 14.1 What is counted, per kind of worker

`Totals` (camelCase JSON, stored in `run.json`): `requests`, `inputTokens`, `outputTokens`, `cost` (USD), each a number or **`null` =
not reported** (never 0 for "unknown"); `seconds` (wall time of the workers, always known); `unreportedRequests` (requests counted
whose answer carried no token counts, while others did: the page says "n without counts"); `unpricedRequests` (as that, for cost);
`refused` (reports that held a value out of range, 14.3).

| Worker | Source of the numbers | Not reported when |
|---|---|---|
| a subagent (planner, implementer, reviewer) | every model answer that ends well in the loop of its session (`Agent::set_usage_tap`, called where `usage.md` section 2 counts the turn's tokens): `requests` +1, tokens from `ModelResponse.usage`, `cost` from `usage.cost` | the answer has 0 input and 0 output tokens (a real answer always has input), or no cost |
| a coder, Claude Code | the `result` line: `num_turns` as `requests` (turns of the tool, as it counts them), `usage.input_tokens` and `usage.output_tokens` (cached input is not added), `total_cost_usd` (the tool's own figure, shown "as the tool reports it") | any field the line lacks |
| a coder, OpenCode | each `step_finish`: one request, `part.tokens.input`, `part.tokens.output`, `part.cost`, summed | a step without them |
| a coder, Antigravity | nothing: its output has no counts | always |

A request that failed has no usage and is not counted (as `usage.md` section 2). Requests a worker's session makes outside its turn loop
(a compaction summary, an image description, a title) are in `usage.sqlite` only. A **price list is never used**: no cost is made from
tokens, and a model whose answers report no cost has `cost: null` ("not reported").

**Which task**: the engine knows the session of every worker (`Engine.workers`: session -> run, task). A session whose parent chain in
the subagent registry reaches a worker counts toward the worker's task (a subagent a worker started). Today the depth rule (`agents.md`
section 2) stops a worker from starting one, so the chain is one link long; a coder's own helpers are inside the tool's totals. The planner has
no task: its numbers go to the run only (`plannerUsage` and `usage`). Wall time is the end's `seconds` of each worker (the time it ran, not
the time it queued).

### 14.2 Where it is stored and shown

`Run.usage` (everything, planner included), `Run.plannerUsage`, `Task.usage` (all attempts), `WorkerRecord.usage`, `Attempt.usage` (15.1). They
are written with each change of the run (`run.json`, atomically), so they survive a restart and stay with a finished run. Shown: on the board
(the run's header, the task row), on the run page (Plan tab: a column per task and a line with the run's total; Overview), in the run's report
(a total line and a line per task; engine-written numbers only), and in `workflow_status` (the same lines). `GET /api/runs/:id` carries all of it.

### 14.3 Numbers from a tool are untrusted data (security work)

What a coder's stream says is data. Every number is range-checked before it is added: tokens at most 1e9 per report, requests at most 100000,
cost finite, not negative and at most 10000; a value out of range (negative, fractional where a count is meant, absurd, NaN) is **refused**:
it counts as not reported, `refused` rises, and the page says "n values refused". The sums saturate and never overflow. Text that comes with
them (an end reason, an error) is cut, has control characters removed, is shown as text by the page (escaped, never HTML) and in the report
stands on lines that start with `|`; the report reaches a model only fenced as data (13.8).

### 14.4 Tests

Core, scripted model (usage set per answer): counts per task and run, a worker with no usage ("not reported", not 0), a partial one, the
planner in the run only, a worker's helper counted to the task, a coder fake stream with and without numbers, the range check on each field,
the totals after a restart and in a finished run, the numbers in the report and in `workflow_status`. Daemon: the adapters' parse of the
documented lines ("from documentation, not recorded", listed as not verified) and the API.

## 15. A new attempt for a failed task (H2, v0.0.3)

### 15.1 Attempts

A task keeps its **attempts** (`Task.attempts`, at most 20): `{n, startedAt, endedAt, worker, model, auto, outcome, transient, reason,
usage}`. An attempt opens when a worker is about to start for a task that has none open (the first time, after a new attempt, after Continue)
and ends when its task reaches a final state (`done`, `failed`, `dropped`, `stopped`; `reason` is the error for `failed`), or is cut off
(`paused`, `restarted`). A task that waits for a usage limit keeps its attempt open (parking is not a failure). `auto` says the attempt was
started by the engine after a transient failure. `worker` is the implementer's `kind:profile` (the reviewer's when there is none). A worker
of attempt n+1 is always **new**: the implementer session of an earlier attempt is not resumed.

### 15.2 The one automatic new attempt

Only these ends are **transient**, and they are read from the engine's own error text of a **subagent**, never from words a tool or a model wrote:

| End reason | Where it comes from |
|---|---|
| the provider could not be reached | the turn's error is of class `down` (`ErrorClass::of`, `agent/notice.rs`: connection refused or reset, unreachable, DNS, timed out, 502, 504, gateway) and not one of the classes tested first (quota, key) |
| a request timeout | the error starts with `the model did not answer in ` (the 300 s limit of a worker's request, `agent/mod.rs`) |
| the daemon restarted | `recover` ends the open attempt of a task that was working with `restarted` |

A subagent failure of the first two kinds gives **one** new attempt: the attempt ends `failed` with `transient: true`, `Task.autoRetries` becomes
1, attempt n+1 opens with `auto: true`, the task keeps its stage (implementing, changes or in review), and a notice says so. A second transient
failure of the same task (without the owner's Retry between) fails the task: `<reason> (the new attempt failed the same way)`. So a task
makes **at most 2 attempts without the owner**. A restart is different on purpose: a restarted run is `paused` and never continues by itself
(3.5, unchanged); the cut attempt ends `restarted` and the owner's **Continue** opens the next one (not an automatic retry, so it does not
use `autoRetries`).

**Never retried automatically**: a usage limit (it parks, 13); a key the provider rejected (`ErrorClass::Key`); a quota or busy answer; a model
that gave no answer (`NO_ANSWER`); a refusal (no distinct end reason exists: it ends as one of the others); a worker that gave no report; a
reviewer's `changes` (the loop of 3.3 and `needs_owner`) and a malformed verdict; a coder's failure whatever its text says (a coder may have
run commands, and its words are untrusted: 14.3); a stop or a pause by the owner; a second transient failure; a failed check (the engine runs
none until H3; then it never retries one by itself). Everything not in the table above is **not** retried: the list is the whole rule.

### 15.3 The owner's Retry

`POST /api/runs/:id/tasks/:task/retry` (owner routes only; no tool of the Brain, no route of `/api/agent/*`, not in MCP): a `failed` task goes
back to the stage it failed in (derived from its rounds: no round -> implementing; a round with no verdict -> in review; a `changes` verdict
-> changes), `error` and `park` are cleared, `parks` and `autoRetries` are 0 (the owner's decision renews both), and the next worker opens attempt
n+1 with `auto: false`. Its dependents: a `blocked` task whose blocking tasks are no longer failed, dropped, stopped or blocked goes back to `waiting`
with its error cleared, repeatedly (a chain), so `blocked` is no longer final for them. Today (before H2) a failed task leaves its dependents
`blocked` for good and the run `failed` when nothing else runs. Allowed when the run is `working` or `parked`, and when it is `failed` (the run
**reopens**: `working`, report and stack are written again when it ends); 409 for `paused` ("continue it first"), `stopped`, `done`, or a task
that is not `failed`. A task with 20 attempts is refused. The Brain's tools are unchanged: `workflow_run` and `workflow_stop` ask
(`always_ask`), `workflow_answer` and `workflow_status` do not, and none can retry a task.

### 15.4 Worktrees

A new attempt of a task with `isolation: worktree` works in the task's **existing** worktree on its **existing** branch: `ensure_worktree`
runs only when the task has none, nothing is reset, cleaned or recreated, the commits of earlier rounds stay, and the implementer's brief
says files may already be changed (as after Continue). KAgent's commit after the round (13.6) goes on top.

### 15.5 Tests

Injected clock and scripted model: each transient end retries once (unreachable, request timeout); each other end never retries (key, quota,
no answer, a coder failure with "connection refused" in its text, a limit parks instead, a reviewer's rejection, a stop); a second transient
failure fails the task; a task makes at most 2 attempts without the owner; the owner's Retry from `failed` in a working run and in a failed
run, dependents (a chain, one blocked by another dropped task stays blocked), the 409s; a retry in a temporary git repository continues on the
same branch with its commit intact; restart in the middle of an attempt (`restarted`, then Continue opens the next); attempts and usage
survive a restart.
