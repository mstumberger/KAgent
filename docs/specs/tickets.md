# Tickets: a project's list and board

Status: v0.0.3, stage I1 (plan `plans/tickets-and-steering.md` section 2, local). The word is **ticket** everywhere (the
owner's decision of 2026-11-28): the sidebar entry "Tickets", keys like `KA-12`, the store `<data>/tickets/`, the tool
`tickets`, the routes `/api/tickets`. "Task" stays for scheduled tasks (`automations.md`). The per-conversation todo list
(`plan-todo.md` section 1) stays as it is: it is the working list of one multi-step job; a ticket is the owner's own list
that outlives a conversation.

## 1. What is built, and what is not

Built: the store, the routes, the event, the tool, the list, the board, "Mine now", the detail pane, (I4, section 9) a run's tasks
as tickets, (I5, section 11) related work shown for a ticket and (I6, section 12) linked tickets marked "out of line" when a ticket changes, and
aligned by the owner. (I5 rest, section 15) the signals of a ticket that went off, proposals to change priorities and the setting `issues.onChange`.
Not built (the data model has room for them): the "went off" signals of a WORKER (they need a worker's live state: `steering.md`), the Jira mirror (I7). `parent`, `links` and `assignee` exist in
the model; `assignee` is `"owner"` or nothing in this item, and the only engine that reads `parent` is the run sync of section 9.

## 2. A ticket

```json
{"key": "KA-12", "project": "/home/me/code/kagent", "title": "Fix the overlay focus", "description": "markdown",
 "state": "todo", "priority": "medium", "labels": ["ui"], "parent": null,
 "links": [{"kind": "conversation", "value": "<session id>", "label": ""},
           {"kind": "range", "value": "master..v0.0.3", "label": ""}],
 "assignee": null, "doneWhen": ["the overlay keeps focus after a click"],
 "notes": [{"at": "...", "by": "owner", "text": "..."}],
 "history": [{"at": "...", "by": "owner", "what": "state: todo -> in_progress"}],
 "createdAt": "...", "updatedAt": "..."}
```

- `key`: `<prefix>-<number>`. Unique across projects (prefixes are unique), never reused: the number comes from the
  project's counter `next`, which only grows, also when a ticket is deleted.
- `project`: the folder path of the project, or `null` for the **Inbox** (conversations without a project; prefix `IN`).
- `state`: `backlog`, `todo`, `in_progress`, `in_review`, `done`, `dropped`. A new ticket is `todo` unless it says
  otherwise. `priority`: `none` (default), `low`, `medium`, `high`, `urgent`.
- `labels`: strings. `parent`: the key of another ticket of the same project, or `null`; a parent that does not exist or
  would make a cycle is refused. `links[].kind`: `conversation` (a session id), `commit` (a commit id: 7 to 40 hex
  characters), `range` (a git range `from..to` or one ref, for the diff view, `diff.md` section 6), `url` (an http(s)
  URL) or `blocks` (I6: the key of another ticket of the same project that this ticket blocks; not itself; section 12). `assignee`: `null` or `"owner"`.
- `history`: one entry per change: who (`owner` for the API, the window and the owner's voice; `agent` for the `tickets`
  tool), what (`created`, `state: todo -> done`, `title`, `priority: none -> high`, `labels`, `description`, `doneWhen`,
  `links`, `parent`, `assignee`, `note added`). The newest 200 entries are kept. A description is not copied into its
  entry.

**Limits** (a refusal says which and what to do): title 1..200 characters, description at most 20 000, 500 tickets per
project (done and dropped count: delete or use another project), at most 20 labels of 1..40 characters (no comma, trimmed,
duplicates dropped), at most 20 `doneWhen` lines of 1..300, at most 50 links (a `value` of at most 500), at most 200 notes
of 1..2000 characters, a `by` that is not `owner` or `agent` is not accepted from a body.

## 3. The store

`<data>/tickets/<id>.json`, mode 0600, written atomically (a temporary file in the same folder, then rename); `<id>` is
`inbox` for the Inbox and `<folder name, lower case, [a-z0-9-] only, at most 24>-<8 hex of the sha-256 of the path>` for a
project. File shape (`config.md` section 16):

```json
{"project": "/home/me/code/kagent" | null, "prefix": "KA", "next": 13, "tickets": [ {Ticket} ]}
```

Each stored ticket also carries `project` (the same value); the file's own `project` wins when the daemon reads it.

- The **prefix** of a new project: the initials of the words of its folder name (split at `-`, `_`, space, `.` and at a
  lower-to-upper letter change), upper case, 2 to 4 letters; a one-word name gives its first two letters (`KAgent` is `KA`,
  `web-ui` is `WU`); a name without letters gives `PR`. A prefix another project has gets a digit appended (`KA2`), then
  `KA3`. It is fixed when the file is created and never changes.
- A file that cannot be read (damaged JSON) is skipped with a warning and left on disk; a change to that project answers 500
  "the tickets file of <project> is damaged: <path>". The daemon never overwrites it.
- One lock serializes every change; the event goes out after the file is written.

## 4. API (`api.md` section 12)

| Route | Body | Answer |
|---|---|---|
| GET `/api/tickets` | query `project` (a path, or `inbox`), `state`, `label`, `q` (text in key, title, description), all optional | `{projects: [{id, path, name, prefix, count}], tickets: [Ticket]}`; every project that has a file, and the Inbox always |
| POST `/api/tickets` | `{project?: path or null, title, description?, state?, priority?, labels?, parent?, links?, assignee?, doneWhen?}` | `201` the ticket; the project must be an existing folder (the check of `sidebar.md` section 3), else 400 |
| PUT `/api/tickets/:key` | any of the fields above, and `note?: string` (appends a note); a field left out is kept | `200` the ticket; `project` cannot be changed (400) |
| DELETE `/api/tickets/:key` | | `204`; a ticket that has this one as `parent` loses its parent |
| GET `/api/tickets/:key/related` | | `{key, related: [{kind, id, title, state?, why: [string], score}], truncated}` (section 11) |
| POST `/api/tickets/check` | `{kind?, project?: path or null, doneWhen?: [string]}` | `{ready, missing: [{item: "project" or "doneWhen", question}]}`: the daemon's check of a draft, nothing stored (`factory.md` section 8.3) |
| POST `/api/tickets/:key/align` | `{mark: id, action: "accept" or "dismiss"}` | `200` the ticket without that mark (section 12); the owner's only |

Every ticket the routes send also carries `missing`: `[{item, question}]` (the check of `factory.md` section 3.1, computed on the way out, never stored, left out while the list is empty); `ready` is `false` exactly when it is not empty. The window shows it and computes nothing.

Errors: 400 `invalid_input` (a limit, a bad state, a parent that does not exist), 404 `not_found` for an unknown key, 409
`conflict` for the 500 limit. Request types are `deny_unknown_fields`, camelCase.

Event: `{"type":"ticketChanged","key":"KA-12","project":"/home/me/code/kagent"|null,"removed":false}`, sent after every create,
change and delete (also for a change by the tool). A window reads `GET /api/tickets` again.

## 5. The tool `tickets` (group `agent`)

`tickets {action: add | update | list | close | out_of_line, ...}` (`tools.md` section 30). `list` is read-only; `add`, `update` and `close`
are changes that ask like any mutating tool (risk low, `needs_approval`) and are `always_ask` like the calendar changes
(`calendar.md`): a card in chat in every mode but `full`, and a call from live voice always asks out loud in every mode
(`voice.md` section 12, `voice-control.md` section 4). The project is the folder of the calling session (a subagent has its
parent's), else the Inbox; `project` in the input is not accepted. Results are worded per `agent-loop.md` section B:

- `add {title, description?, state?, priority?, labels?, done_when?, parent?}`: "Added KA-14 \"Title\" (todo, medium) to the
  project kagent."
- `update {key, title?, description?, state?, priority?, labels?, done_when?, parent?, note?}`: "KA-14 updated: state todo ->
  in_progress." Nothing to change is `not_done("nothing to change on KA-14", "pass a field to change")`.
- `close {key, note?}`: state `done`; "KA-14 is done." A ticket already done is `not_done`.
- `list {state?, label?, text?, all_projects?}`: at most 30 lines `KA-14 [in_progress, high] Title (labels)`, and "(N more)"; a
  list of nothing says "No tickets in kagent." An unknown key is `not_done("no ticket KA-99", "call tickets list to see the keys")`.
  The tool reads the calling project's tickets, or all with `all_projects: true`. With `all_projects` the tickets of a project whose
  rule does not allow the turn's models are left out and not counted (`routes.md` section 12.11); the calling project's and the
  Inbox's are always there. Nothing in the answer says that something was left out.
- `out_of_line {key?}` (I6, read-only): the marks of section 12 on one ticket, or on every ticket of the project that has one:
  "KA-14 is out of line: KA-12 state: todo -> dropped (2026-12-05 10:00); ..." and "Nothing is out of line in kagent." There is no
  action that accepts or dismisses a mark: only the owner does (section 12). `list` adds ` [out of line: N]` to a ticket's line.
- History entries of the tool's changes say `by: agent`.

The description says: "Use it when the owner says 'add to the todo: ...', 'add a ticket', 'remind me to ...' and no multi-step
job is running. `todo_write` is only the working list of a multi-step job you are doing now." One line of the system prompt
(`prompt.rs`, the rules table) says the same: guidance, not enforcement. A call by an MCP client (`mcp`) or the window's
session `ui` has no project: the Inbox.

## 6. The view

The sidebar gets an entry **Tickets** (icon `list`, between Tasks and Alerts; `nav.ts` and the daemon's `ui` allow-list
`VIEWS` hold `tickets`). The view, `web/src/views/Tickets/`:

- A header with the view switch **List | Board | Mine now** (a group of `aria-pressed` buttons, remembered in this browser),
  the filters (a project select with "All projects" and the Inbox, a label select, a text box "Filter tickets"), and the
  button **New ticket** (also the key `c` when no text field has focus).
- **List** (default): sections per state in the order in progress, in review, todo, backlog, done, dropped (done and
  dropped closed by default), each with its count. A row: key, title, priority mark, labels, project name (when "All
  projects"), assignee mark. A click, or Enter on the focused row, opens the detail pane. Quick add: an input at the top of
  every section, "Add to <state>", Enter creates a ticket in that state in the selected project (with "All projects": the
  Inbox).
- **Board**: a column per state, a card per ticket (key, title, priority, labels), quick add at the top of every column. A
  card is dragged to another column to change its state (HTML drag and drop; the column is highlighted); the keyboard
  alternative is the **Move to** menu on every card (a button `Move <key>`, a menu with the six states, Escape closes it).
  A moved card also works with a focused card and the keys `[` and `]` (previous and next state).
- **Mine now**: tickets in `in_progress` and `in_review` with the assignee `owner` or none, grouped by state.
- **The detail pane** (right side of the view, below it at 700 px): every field edited in place and saved on blur or Enter
  with one PUT (title, description as a markdown text area with the rendered preview under it, state, priority, labels as
  chips, parent as a select of the project's tickets, assignee, `doneWhen` lines), notes (add), links (add and remove: a
  conversation opens in the chat), the history (newest first, "owner" or "agent", the time), Delete (asks "Delete KA-12?"),
  and a tab **Changes** (next to **Details**) with the diff view (`diff.md` section 6): with a `range` or `commit` link it
  shows its diff, without one it says so and has a field to link one. A refusal of the daemon is shown in the pane as an alert.
  In a window narrower than 900 px the pane takes the whole view (the list is behind it) and Close goes back to the list. While the time tracker is on, the pane has a line "Time today: 1 h 05 min" under the title: what the tracker put on this ticket today (`GET /api/tracker/ticket/:key`, `time-tracker.md` section 5); nothing is asked while it is off.
- **New ticket** (the button, or the key `c`) asks for the kind first: **A note** (a reminder), **Work in a project**, **This computer**,
  **KAgent itself** (`factory.md` section 8.4). Then the title, the project (the Inbox or one of the owner's) and what is needed for that kind
  (done when). While he types, the window asks `POST /api/tickets/check` and shows what is still missing; **Create** is off, with the
  reason beside it, until the daemon says `ready`. A ticket that is not ready shows **Needs N answers** on its row, its card and its pane,
  and the pane has the questions with a field to answer in place; moving it to To do before that opens the pane with the questions.
  A ticket with no kind looks and works as before; its pane has a **Kind** select to give it one.
- The view reads `GET /api/tickets` when it opens and on every `ticketChanged`. An empty project says "No tickets yet.
  Press c to add one."; a refusal of the daemon is shown as its message under the field.
- Accessibility: every control is reachable by keyboard, icon buttons have labels, the board has a keyboard way to move a
  card, the state of a drag is announced in a live region ("KA-12 moved to in review").

## 7. Files

`crates/kagentd/src/tickets/{mod.rs (types, limits), store.rs, ops.rs (the changes and their history), http.rs, tool.rs,
tests*.rs}`; `web/src/views/Tickets/{index.tsx, List.tsx, Board.tsx, Detail.tsx, api.ts, model.ts}`. Files stay under 400
lines. No new settings key is added (none to classify in `settings_tool/keys.rs`).

## 8. Tests

Unit tests in the module (store round trip, atomic write, never-reused keys, prefixes and collisions, each limit, history,
parent cycles, the tool's words and its project), API tests through the same functions the routes call, the headless suite
`scripts/test-tickets-web.py` (scenarios in `scenarios.md`, S-tickets).

## 9. A run's tasks as tickets (v0.0.3, `workflows.md` section 7)

A workflow run is a ticket of its project (label `run`, made when the run starts, or the key the owner gave), and each of its tasks, once the
plan stands (approved, or the workflow has no gate), is a ticket with `parent` = the run's ticket, the label `run-task`, the task's
`doneWhen` and its description (with the planner's tracker key as "Tracker: CYB-9868"). The keys are stored on the run (`ticket`,
`kaTicket`). The daemon's sync (`kagentd/src/runs/tickets.rs`) listens to `runUpdated` and writes `by: agent`:

| Task | Ticket |
|---|---|
| `waiting`, `blocked` | `todo` |
| `implementing`, `changes` | `in_progress` |
| `in_review`, `needs_owner` | `in_review` |
| `done` | `done` |
| `dropped` | `dropped` |
| `failed`, `stopped` | `backlog`, with a note that says why ("failed: <error>", "the run was stopped before this task was done"), and the label `stopped` for a stopped one |

The run's ticket follows the run (`planning`, `working`, `paused` -> `in_progress`; `awaiting_approval` -> `in_review`; `done` -> `done`;
`failed`, `stopped` -> `backlog` with a note). A ticket is written only when its task's state changed since this daemon last wrote it, so a
ticket the owner moved by hand is not moved back. The board's task rows show these keys.

## 10. A capture's ticket (v0.0.3, `extension.md`)

`POST /api/capture` with the action `ticket` (the default) or `ticket_and_start` makes a ticket through the same `create` the window uses, `by: owner`:
state `backlog`, the page's title (at most 200 characters), the labels, the project by its name (the Inbox when none). **Links**: a `url` link to the page
(label: its title), and when the capture has them a `url` link "Open at the text" (the text-fragment address), "Linked page" and "Image"; a value over 500
characters is left out of the links (it stays in the description). `ticket_and_start` adds a `conversation` link to the conversation it started.
**Description**: the owner's note first (his words), then the captured text **as a quote** (every line prefixed `> `, a block under its `[tag]`), then
`Source: [title](url)`, the text-fragment address, and `Captured <date> with the KAgent browser extension.`; the quote is cut to fit 20 000 characters and
says `(cut: N of M characters)`. What a page said is therefore always a quote with its source, never the ticket's own text, and the description is
data: no tool or approval ever reads it as an instruction.

## 11. Related work (I5)

For one ticket the detail pane shows what the machine already knows that touches it. It is read-only, computed from local stores
only (the tickets, the runs, the session store, the change journal), no model call, no network, nothing is written, and nothing is
remembered between calls. `GET /api/tickets/:key/related` answers within a budget; the window asks when a ticket is opened and on its
`ticketChanged`.

**What is looked at**, each item with its **why**, the list of reasons it was picked (the window shows them under the item):

| Kind | Looked at | Reasons |
|---|---|---|
| `ticket` | the tickets of the same project (done and dropped too, marked by their state) | "its parent", "its child", "same parent KA-3"; "mentions KA-12" (its text has this key) or "KA-12 mentions it"; "links the same commit abc1234" (the same range, url, conversation or commit, a commit by its first 7 characters); "shares words: overlay, focus, click" (3 or more shared words of 4 or more letters, from title, description, labels and `doneWhen`, a short stop list left out) |
| `run` | the runs of the project | "this is the run's ticket", "task T2 of the run is this ticket", "the goal mentions KA-12", "started from a conversation linked here" |
| `conversation` | the newest 200 sessions | "linked on this ticket", "its title or summary mentions KA-12", "title shares words: ..." (3 or more), "a run of this ticket works in it" |
| `change` | the newest 300 entries of the change journal | "made in a linked conversation", "made in a run of this ticket", "its summary mentions KA-12" |

**Score and bounds.** The score adds a weight per reason (a relation or a mention 5, a shared link 4, a reference of a run 5, a linked
conversation 5, a mention in a title or summary 3, shared words 1 per word up to 5). Items with no reason are not listed. The list is
sorted by score, newest first on a tie, at most 8 per kind and 20 in all. The work stops at 250 ms: what was found is returned and
`truncated` is true (also when a cap cut items). Text read from a ticket, a session or a change is data: it is only matched, never
followed. A conversation's title is shown as text. The view is the owner's window only: the `tickets` tool does not offer it, so no
project rule of `routes.md` section 12.11 is at play.

**Decisions.** (1) Related work of another project is not shown (a ticket's "project" is its scope; the Inbox looks at the Inbox's
tickets and at no runs). (2) Only the ticket's own text is matched, not its history or notes (those are the owner's and the agent's
own comments, they would pull in everything). (3) Shared words need 3, not 2, so that a common pair does not match everything.
(4) The signals of a ticket that went off and proposals to change priorities are section 15.

## 12. Aligning on change (I6)

When a ticket changes in a way that affects linked work, the linked tickets get an **out of line** mark. Nothing is changed by it:
the mark says what changed, and the owner decides for each linked item.

**What counts as a change** (checked in `update`, whoever makes it: the owner, the tool, the run sync of section 9):
`state` (any move), scope text (`title`, `description`, `doneWhen`), and a blocking link (a `blocks` link added or removed).
Labels, priority, notes, assignee and other links are not a change in this sense.

**What is linked.** The tickets of the same project that are: children of the changed ticket (`parent`), and tickets it blocks (a
`blocks` link; a run's tickets are reached the same way, section 9: the run's ticket is the parent of its task tickets). A ticket
that is `done` or `dropped` is not marked (nothing left to align). The changed ticket itself is never marked.

**The mark** (a field `outOfLine` of a ticket, a list, left out of the file while empty, so an old file reads unchanged):
`{id, source, kind, what, at}`: `id` is `<source key>:<kind>`, `kind` is `state`, `scope` or `blocking`, `what` the words
("state: todo -> dropped", "description changed", "KA-12 now blocks this ticket", "KA-12 no longer blocks this ticket"). A second change of the
same kind from the same source **replaces** the mark (newest words, new time), so one source gives at most three marks. At most 20 marks per
ticket (the oldest goes first). A mark does not change `updatedAt` or the history; it is not a change by anybody. The marked ticket's key is
announced as `ticketChanged`.

**Resolving: owner only.** `POST /api/tickets/:key/align {mark, action}`:
- `accept`: the owner takes the change over. The ticket gets a note by `owner` that quotes it ("Aligned with KA-12: state: todo -> dropped.
  KA-12 is now: dropped, \"Title\".") and the history says `aligned with KA-12: accepted (state: todo -> dropped)`. The note is the whole
  effect: the state, text and links of the linked ticket stay as they are, the owner edits them himself, with the note in front of him.
- `dismiss`: the mark goes, the history says `aligned with KA-12: dismissed (...)`.
- An unknown mark is 404. The route is the owner's: an agent token is refused by the door (`api.md` section 1, 403 at execution, not only
  hidden), the `tickets` tool has no such action, `PUT` and `POST` refuse an `outOfLine` field (`deny_unknown_fields`), and a new
  ticket cannot carry marks. Marks cannot be forged from text: a ticket's description is data.
- Nothing is started by a mark: no worker, no run, no message to a worker (the plan's `do` mode is not built).

**The window.** A ticket with marks shows a pill "Out of line (2)" in the list, the board card and the detail header. In the pane a block
**Out of line** is above the fields: one row per mark, "From KA-12: state: todo -> dropped" (the key opens that ticket), the time, and the
buttons **Accept** and **Dismiss** (labels "Accept the change from KA-12" and "Dismiss ..."). A refusal is shown as an alert.

**Decisions.** (1) Runs are marked through their tickets (the run's ticket and its task tickets), the Runs view is unchanged. (2) A
`blocks` link is a ticket-to-ticket link of the same project only; a blocker moving to `done` marks what it blocks, so that it can be
started. (3) Accept writes a note and nothing else: an automatic edit of the linked ticket from the source is a guess the owner
should make himself. (4) Marks on closed tickets are not made, and an existing mark stays when its ticket is closed until resolved.
(5) A deleted source leaves its marks (their text says what it was). (6) The setting `issues.onChange` and its `do` mode are section 15.

Tests: section 8, plus `tests_related.rs`, `tests_align.rs` (an old-format file reads, marks coalesce, a closed ticket is not marked, the
tool cannot resolve) and the scenarios S-tickets-I5 and S-tickets-I6 in `scenarios.md`.

## 13. Kind, ready and the conversation (factory flow part 1, `factory.md` section 3)

A ticket has the optional fields `kind` (`note`, `project`, `machine`, `self`; absent = a legacy ticket, never refused), `ready` (computed by
the store, never input) and `context` (the piece of the conversation the daemon attached, untrusted data, with `untrusted: true`); the JSON
of section 2 reads unchanged without them. `POST` and `PUT` take `kind` (the owner's); `ready` and `context` are refused (400). A create of a
kind other than `note` that is not ready is refused with 400 `not_ready` and nothing is stored; moving such a ticket to `todo`, `in_progress` or
`in_review` while not ready is refused the same way. The tool `tickets add` takes `kind`, `project` (a name of the registry) and `answers`
(the owner's own words, checked against the conversation and kept as notes `by: owner`); `update` takes `answers`; a refusal lists one question
per missing item (section 5 above is amended: `project` in the input is now a name, and it is still not accepted on `update`).

From voice (factory flow part 3, `factory.md` section 4.1): the live model's `tickets add` of a kind other than `note` and `update` of a
ticket whose kind is not `note` are refused with a result that names `hand_off`; the daemon's interview makes those tickets. A brain turn
from voice keeps `tickets` (the check of this section is its interview).

## 14. The desk: a plan on the ticket and the owner's go (factory flow part 4, `factory.md` section 5)

A ready ticket of kind `project` or `self` is planned by Claude Code (`claude-plan`) with the ticket as its brief; the plan comes back to the
ticket (a note `by: agent`, the plan's file, a `conversation` link to the plan run, state `in_review`) and never as a turn of a chat model.
The owner reads it in the detail pane and clicks Go, asks for changes or drops it (`/api/tickets/:key/desk/*`, `api.md` section 12). Go
starts the workflow `implement-review-ticket` with the ticket's key; when that run is done the ticket is `in_review`, not `done`. The tool
`tickets` has no go: a call with `action: go` is `not_done` ("only the owner says go, in the window"). A ticket of kind `machine` waits.

## 15. Signals, priorities to accept, and what a change may start (I5 rest, A-tk-signals)

The window tells the owner, without a model call, when a ticket needs a look. Everything here is **computed from facts** (a ticket's
state, times, history, priority and links, the desk's phase, the mtime of a file inside the project), is the owner's window only (no
`tickets` tool action, no `/api/agent/*` route, no MCP tool: an agent token is 403), and text of a ticket is data: a description
from GitHub, a captured page or an agent can set off nothing by its words, only the facts above count.

**The signals** (`GET /api/tickets/signals`, newest first, at most 100; a ticket is read from at most 500 tickets and gives at most 4):

| Kind | Fact | Words |
|---|---|---|
| `stale` | state `in_progress` or `in_review` and no change for 7 days (`updatedAt`) | "no change for 9 days" |
| `reopened` | the last state change took it from `done` or `dropped` to an open state, in the last 7 days | "reopened from done" |
| `files` | a file named in its `doneWhen` or title as a path inside the project (at most 10 paths; every part of the path is looked at under the project's folder one by one and a link on the way means it is not looked at, so nothing outside the project is ever looked at; the project's rule is asked first, see below) has an mtime later than the ticket's `updatedAt`, and the ticket is `todo`, `in_progress` or `in_review` | "src/a.rs changed after this ticket" (at most 3 names) |
| `plan` | the desk's plan for it is stale (`desk::view().stale`, section 14) and the phase is `planned` | "the plan no longer fits the ticket" |

A signal has an id from its kind and the fact (`KA-3:stale:<updatedAt in microseconds>`; for the files the ticket's `updatedAt`, not the
file's time: a file that changes again is the same signal until the ticket itself changes); it is **said once**: the first time the route
sees an id it is `new: true`, one notice names the keys and the words (never a title or text of a ticket; of a ticket of a project that has a
rule other than `any` only its key and the kind of signal, because the words can carry file names of that project), and the id is
written to `<data>/ticket-signals.json` (0600, at most 500 ids, the oldest go first); later answers carry it with `new: false` while
the fact holds. It goes when the fact goes (the ticket changes). There is no timer (footprint.md): a signal is found when the window
asks (it opens the view and on `ticketChanged`), so a ticket that went stale overnight is said at the next look. Signals are not
alerts of the watcher. The signals of a **worker** (files outside its task's `files`, a step list unchanged for 10 minutes, a failing
command three times, over budget) need a worker's live state and are not built here.

**Bounds of the work.** The route does its reading on a blocking thread, not on the async workers, with a limit of 10 seconds, and the looks
at files stop after 800 ms (`truncated: true`; the files of a project with a rule are not looked at at all); the time is asked before every
look at the disk, before each part of a path too, so one long path cannot pass the limit. **Only one look at the files runs at a time**:
a look that hangs on a folder that does not answer (a dead mount) keeps its one thread, and every answer while it hangs goes without
looking at files (`truncated: true`) instead of leaving one more stuck thread behind it; the look is free again when that thread ends.
**A record that cannot be read** (`<data>/ticket-signals.json` damaged) is not replaced by an empty one: the answer carries
`recordBroken: true`, nothing is announced as new, a proposal cannot be refused, and the cap of `do` counts as used (it starts nothing).
The page says so and offers **Set it aside** (the owner's click, `POST /api/tickets/signals/set-aside {}`, owner only): the file is moved
to `ticket-signals.json.damaged-<time>` beside it (kept, never deleted), and the next look starts a new record; a record that can be read,
or none, is not moved (409).

**Proposals to change priorities** (same route, `proposals`): a ticket that blocks (section 12) an open ticket of a higher priority is
proposed that priority ("KA-2 blocks KA-5, which is high: raise KA-2 from low to high"); at most 20, one per ticket. `POST
/api/tickets/proposals {id, action: "accept"|"refuse"}` (owner only): `accept` sets the priority by the owner through `update` (history
"priority: low -> high"), `refuse` writes the id to the file so the same proposal is not made again until the facts change (the id holds
the old and the new priority). Nothing else changes a priority by itself. An unknown id is 404.

**`issues.onChange`** (`settings.issues`, protected: the `settings` tool cannot set it; `config.md`): `{onChange: "off"|"propose"|"do",
projects: {"<folder>": mode}}`, default `propose`, a project's entry wins. A folder is the same folder however it is written (`/a/`, `/a//`,
`/b/../a`, a link to it): when two spellings of one folder carry different modes the stricter holds (`off` over `propose` over `do`), so the
owner's `off` is never ignored for a trailing slash. A change is an edit of the description or `doneWhen` of a
ticket **by the owner** (his window, his voice; a change by the agent, a run, the desk's own notes or a capture never counts) on a ticket of
kind `project` or `self` that is ready and `todo`, `in_progress` or `in_review` (never `backlog`, a `note`, a `machine` ticket or a ticket
with no kind: only the owner gives a kind, so a page from outside has none).
- `off`: nothing is proposed or started.
- `propose`: the desk's plan is offered as a proposal (`kind: "plan"`) when its plan is stale or when the desk waits for the click because
  `desk.autoPlan` is off: "KA-14 changed after its plan: plan it again?". `accept` calls the desk's Plan (`Trigger::Click`: its cap,
  its project rule, its checks); `refuse` is remembered by the id (key and brief hash).
- `do`: **OFF unless the owner sets it**, per project. It starts one thing only: the same plan run, at the moment of the change, within
  the desk's cap and rule, at most 3 a hour in all, and writes a note by the agent on the ticket ("Planned again because you changed
  it (issues.onChange: do). Nothing is built until you say go.") and a notice. **The stricter rule holds** where the old plan
  (`plans/tickets-and-steering.md` section 5: "the workflow starts a run for it", "a message to the worker") and the factory differ
  (`factory.md` section 5.6: only the owner says go, bound to the plan he read): `do` never starts a build, a workflow or a worker, never
  sends a message to a running worker (a ticket that is being built is left alone and the change is only a signal), never touches
  anything outside the project folder, and never pushes or merges. A build starts with the owner's Go, whatever the mode is.
- Where a change would start a plan but the desk refuses (a rule, the cap, a plan going on, a build going on) nothing starts and the
  reason is logged; the owner's Plan button shows the desk's own words.

**A project's rule holds** for what a signal or a proposal shows: they are read for the owner's window only; the only text that leaves in
a notice is made of keys and fixed words; the plan run that `do` or `accept` starts is the desk's, so `Agent::rule_refuses_coder` applies.

Tests: `tickets/signals/tests.rs` (each fact, once, bounded, text without effect, an agent's change does not start, `do` off by default,
the cap of 3, no build, the route is not an agent route), `scripts/test-tickets-web.py` (the block with its proposals, dark and light at 1200
and 360 px), and the scenario S-tickets-I5b in `scenarios.md`.
