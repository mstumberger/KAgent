# Flows

Status: v0.0.3. This file holds what lets the owner see and steer workflows (`workflows.md`) from where they work. It will grow section by
section; section 1 is built.

## 1. A workflow for a conversation

The owner chooses a workflow in the composer, next to Plan. The next message they send then starts a run of it, through the same
`POST /api/runs` as the New run form, with all of its checks (project folder, goal, workflow, limit of active runs, check commands). There
is no second way to start a run, and the `workflow_run` tool is unchanged.

### 1.1 The stored choice

- `SessionMeta.workflow: string | null`: the name of the workflow, nothing else. A session file without the field loads as `null`. It is
  sent as `null` when none is chosen. It stays until the owner clears it, like plan mode; a fork does not carry it.
- `POST /api/sessions/:id/workflow` with `{"name": "<workflow>"}` sets it and `{"name": null}` clears it; the answer is
  `{"workflow": "<name>" | null}`. A body of another shape is 400 `invalid_input`; an unknown session is 404; a workflow that does not
  exist (or whose file is not valid) is 404 `not_found` and nothing is written; the session of a subagent is 409.
- A change emits `sessionMetaChanged {sessionId, meta}` (the event every change of a session's meta uses); a call that changes nothing
  emits none.
- A paired phone treats the route as it treats the plan route.
- A workflow deleted after it was chosen stays chosen; the start refuses it with the daemon's sentence and the owner clears it.

### 1.2 The chip and the chooser

- The composer bar has a "Workflow" chip next to Plan. While a workflow is chosen the chip shows its name and is lit.
- The chip opens a chooser above it: a search box (name and description), a "None" row that clears the choice, and the workflows of
  `GET /api/workflows`, the shipped ones first, each with its description under its name. The current one has a check mark. Arrow keys
  move, Enter picks, Escape closes.

### 1.3 The next message starts a run

- While a workflow is chosen the placeholder of the input says that the message will start a run of `<name>`.
- The text is the goal; it is not sent as a message and is not stored in the conversation. The call is
  `{workflow, project, goal, session}` with the conversation's project folder and its id.
- A conversation without a project folder starts nothing: the line under the composer says to attach one with `/project <path>`, and the
  text stays. (The New run form shows the folder it picks; the composer has no place to show one, so it picks none.)
- A refusal of the daemon is shown, in its words, under the composer, and the text comes back to the input.
- A run takes text only: with an image or a PDF attached nothing starts and a notice says so.
- What is not a goal: the commands of the composer (`/new`, `/compact`, `/plan`, `/btw`, ...) and any other line that begins with a
  `/<name>` word (a skill), which go as they always do. An armed Plan toggle stays armed: the run has its own approval of the plan.
- The agent's turn that runs at that moment is not touched; the run works beside it.

### 1.4 `/run <workflow> <goal>`

The same start, once: it does not change the stored choice. The first word after `/run` is the workflow's name, the rest (also several
lines) is the goal. `/run` without both shows how to write it. It works in the composer of the chat only.

### 1.5 The run cards

- The conversation shows a card for every run whose `originSession` is this conversation (also one the `workflow_run` tool started),
  oldest first, after the messages: the workflow's name, the goal, the state, done/total tasks, "Open run" (the run in the Runs view) and,
  while the run has not ended, "Stop" (`POST /api/runs/:id/stop`).
- The cards come from `GET /api/runs` (its rows carry `originSession`) and are read again on `runUpdated`, so they are there after a
  reload and move while the run works. The goal is read from `GET /api/runs/:id`; until then the run's title stands there.
- The goal, the title and the workflow's name are shown as text.

### 1.6 Not here

A Flows section in the main menu, a canvas or a picture of a workflow, workflows as graphs, a conversation whose every turn a flow drives,
the phone app.
