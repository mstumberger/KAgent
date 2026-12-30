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
(I7, section 16) the mirror of one ticket to a Jira issue by the owner's click.
(Section 15.1) the "went off" signals of a WORKER, from the daemon's live record of it (`steering.md`). `parent`, `links` and `assignee` exist in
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
| GET `/api/tickets` | query `project` (a path, or `inbox`), `state`, `label`, `q` (text in key, title, description), all optional | `{projects: [{id, path, name, prefix, count}], tickets: [Ticket]}`; every project that has a file, and the Inbox always; a ticket may carry `desk: {phase, position, reason, canStart}` (`factory.md` section 12.11) |
| POST `/api/tickets/:key/move` | `{project, kind, doneWhen?}` | `{ticket, from}`: an Inbox ticket into a project, as a new ticket; the owner's window only (`factory.md` section 12.11) |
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
  every section, "Add to <state>". With "All projects" or the Inbox, Enter creates a ticket in that state in the Inbox; with a project
  selected, Enter opens the New ticket panel with the title, that project, the kind `project` and that state (`factory.md` section 12.11).
- **Board**: a column per state, a card per ticket (key, title, priority, labels), quick add at the top of every column. A
  card is dragged to another column to change its state (HTML drag and drop; the column is highlighted); the keyboard
  alternative is the **Move to** menu on every card (a button `Move <key>`, a menu with the six states, Escape closes it).
  A moved card also works with a focused card and the keys `[` and `]` (previous and next state).
- **The desk on a card and a row** (`factory.md` section 12.11): what the list's `desk` says (queued, planning, plan ready, building, held
  and why); a ticket with no kind says "No kind: will not start" and has the picker; the To do column says whether a move starts a plan.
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
lines. No new settings key is added by I1 (the Jira mirror's `tickets.jiraMirror` is section 16, protected).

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
data: no tool or approval ever reads it as an instruction. The ticket carries `outsideText: true` (section 14).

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

A ticket can also come from a finding of the security checks, by the owner's click only (`security-checks.md` section 20.2): label `seccheck`,
`outsideText: true`, a fixed description with the finding id and no evidence text, and one open ticket per finding.

## 14. The desk: a plan on the ticket and the owner's go (factory flow part 4, `factory.md` section 5)

A ready ticket of kind `project` or `self` is planned by Claude Code (`claude-plan`) with the ticket as its brief; the plan comes back to the
ticket (a note `by: agent`, the plan's file, a `conversation` link to the plan run, state `in_review`) and never as a turn of a chat model.
The owner reads it in the detail pane and clicks Go, asks for changes or drops it (`/api/tickets/:key/desk/*`, `api.md` section 12). Go
starts the workflow `implement-review-ticket` with the ticket's key; when that run is done the ticket is `in_review`, not `done`. When the
build's run ends (done, failed or stopped) the desk's phase goes from `building` to `built`, and the ticket can be planned again
(`factory.md` section 5.4). The tool
`tickets` has no go: a call with `action: go` is `not_done` ("only the owner says go, in the window"). A ticket of kind `machine` waits.

**A move to `todo`** (`factory.md` section 12, security work): in a project where the owner switched it on (`desk.auto`, off by default), HIS move of a
ready ticket to `todo` in the window starts the plan, and only the plan. The store learns who moved a ticket from the caller (`Mover`,
`tickets/mover.rs`), never from a field; `create` and `update` mean "somebody else" and start nothing by a move. The tool, a voice call, an agent
token, a capture, a run, the self queue, Telegram and Jira are all "somebody else".

`outsideText` (true only on a ticket made from a capture; left out while false; refused in a body; an edit keeps it, only `textIsMine: true` from the owner's window clears it, `factory.md` 12.3): the text came from outside KAgent. It is fenced as untrusted in
every brief, a move never starts the ticket, and the mark goes when the owner changes the description in the window.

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
alerts of the watcher. The signals of a **worker** (silent, looping, off scope, over budget, steered and ignored) are live and are section 15.1.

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
with no kind: only the owner gives a kind, so a page from outside has none). A ticket with `outsideText` never counts either: a kind given to
a captured page and a done-when line typed with it plan nothing (`factory.md` section 12.3).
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

### 15.1 The signals of a worker (A-tk-worker-signals)

A ticket that a workflow run is building (a task of a run whose `kaTicket` is the ticket's key, `workflows.md` section 7) has a **worker**: the
subagent or coder of that task that runs now (a `WorkerRecord` with no `endedAt` whose child is `running`). Its signals say that the worker
went off its track. They are in the same answer (`GET /api/tickets/signals`, the owner's token only: an agent token is 403, so a worker's
state is never widened to an agent) as `workerSignals`, a list apart from `signals`, because they are **live**: they are not said once, have
no notice, are not written to `ticket-signals.json`, and are gone the moment the fact is gone or the worker ends (a finished or absent worker has
none). At most one of each kind per worker, at most 4 per ticket, at most 100 in all.

**Only KAgent's own records count.** Every rule reads: times the daemon wrote (the start of the worker, the last model request or tool call,
the time of each owner's note), counters the daemon keeps (calls in a row, the usage totals of the task), and the paths the worker's file tools
named (`steering.md` section 2). Never what the worker said: its text, its report, a `report_progress` step title or its own claim ("I am stuck",
"I am done", "I am not looping") changes nothing, whichever way it points. The words shown are fixed words, numbers and at most one tool NAME
(see below); no argument of a call, no path, no line of a tool's output and no text of the worker is shown.

| Kind | Rule (from the daemon's record) | Words shown |
|---|---|---|
| `silent` | the worker runs and its last activity (`active_at`: a model request, or the start or end of a tool call; its start before any) is `WORKER_SILENT_MINUTES` = 10 minutes old or older; while its last call has not ended (status `running`) the limit is `WORKER_SILENT_RUNNING_MINUTES` = 30, because a build or a test is a long call | "no activity for 12 minutes" |
| `looping` | the worker made the same call (tool name and input equal) `WORKER_LOOP_CALLS` = 5 times in a row, or the same tool returned an error with the same text `WORKER_LOOP_ERRORS` = 3 times in a row (an answer that is not an error, or a different call or text, ends the row) | "the same call of edit_file 5 times in a row" or "the same error of shell 3 times in a row" |
| `off_scope` | the task has `files` (the planner's list) and the worker wrote (`write_file` or `edit_file`, `changed: true`) a file that is not one of them or inside one of them, after the path is made relative to the task's worktree or else the project and cleaned of `.` and `..` (a path outside both, or that leaves them by `..`, is outside). A task with no `files` has no allowed set: no signal | "wrote 2 files outside the task's files" (a count; never a name) |
| `over_budget` | the run's definition or the owner's raise gives the task a limit (`budget.task`, the step's, the owner's raise: the same `task_limits` the gate enforces) and the task's usage now (requests, tokens, minutes with the live seconds of the worker: `Used::of`) has reached it. No limit: no signal. The gate parks the task at its limit, so this is seen for the request that was in flight and for the units the gate does not stop at once | "tokens 12000 of 10000" (the first unit that reached its limit) |
| `steered_ignored` | the owner's latest note to the worker (`agent_tell`, `steering`) is older than `WORKER_IGNORED_MINUTES` = 5 minutes and the worker's last tool call started or ended before the note (or it made none), so it did no step after it (the record keeps the time of the latest start or end; a result of another tool, as with parallel calls, moves it to its end) | "your note 7 minutes ago: no step since" |

**Coders.** A worker that is a coder (Claude Code and the other programs a workflow runs as a worker) writes its own stream: KAgent has no
record of its calls, files or answers of its own. For a coder only **two** signals are known: `over_budget` (KAgent's usage, as above) and
`silent`, from the time KAgent's own clock saw an event arrive from the coder's process (a line or a call it started or ended: the fact and
the time, never what it says), with the long limit (`WORKER_SILENT_RUNNING_MINUTES`, 30), because a call that runs shows no events.
`looping`, `off_scope` and `steered_ignored` are **not known** for this kind of worker: no word of the coder (its paths, "done", its steps)
raises or clears any signal, the pulse of a coder holds none of them, and the page marks a coder's signal with "looping, off scope and
ignored notes are not known for this kind of worker" (the field `external` of a worker signal). Reading the task's worktree with `git`
for off scope is not built (a program spawned per look; the footprint rules).

A call KAgent refused (its write set, the sandbox, the owner) counts as an error for the row of the same error (`looping`): the refusal text is
KAgent's own. The root of `off_scope` is the task's worktree when it has one (a write in the owner's own checkout is outside), else the
project; an entry of `files` that is the root itself or lies outside it allows nothing, and when no entry is left the signal is not known
(no signal), never "everything is outside".

The tool name shown is cut to 40 characters and kept to letters, digits and `_ - . :` (anything else is dropped), so it is one line of plain
text. The page renders every word as text (React text, never HTML). A worker whose task has no ticket, or a ticket that is closed, shows
nothing. `what` words of a ticket of a project with a rule are not sent in a notice (there is no notice); the route is the owner's window only.

**How it is computed.** The route reads a **snapshot**: the engine's runs (a clone under its own short lock), and for each running worker one
`Pulse` (`kagent-core` `agent/children/registry/pulse.rs`: a copy of the child's status, times, last action, the owner's notes, the changed paths and the
two counters of calls in a row, taken under the registry's lock and returned at once). The rules are pure functions over that snapshot
(`tickets/signals/worker.rs` and `worker_scope.rs`, which also holds the source of the snapshots over the engine's runs) and the clock; no lock is held while they run, nothing is awaited under a lock, and the worker
is never asked or slowed down (at the end of a call the counters are two integer compares: the hash of an input or an error text, the first 64 KiB and the length, is made before the registry's lock is taken). The counters are in memory: a restart of the daemon
starts them again (a worker does not survive a restart either).

Not built: a signal for the **tokens a worker streams** inside one long answer (the daemon records the start of a request, not each token), and the
stall of `budget.stall` (that one is the engine's own hold, `workflows.md` section 17.7: it stops the worker; these signals only tell).

Tests: `tickets/signals/tests_worker.rs` (each rule at its threshold and one step before, a finished or absent worker, a worker whose own text says
it is stuck, looping or done changes nothing, a coder has only silent and over budget, the words are one bounded line, the route carries
`workerSignals`), `tickets/signals/tests_source.rs` (which workers the snapshots see, the worktree as the only root, a coder has no off
scope), `agent/children/registry/tests.rs` and `registry/pulse.rs` (a coder's events move its activity and its claims are not in its pulse, the
same refusal three times is looping, the bounded hash), the 403 of an agent token is `agent_api/tests_walk.rs` (the sentinel
`/tickets/signals`: every owner route is walked),
`scripts/test-tickets-web.py` (the mark).

## 16. The Jira mirror (I7)

The owner can make a Jira issue of ONE ticket, push its summary and description to that issue again, and read the issue's status and
summary back. Text goes one way (KAgent to Jira, on the owner's click); what Jira says is only shown. **Security work**: it writes to an
outside account of the owner. It reuses the Jira backends of the time tracker (`time-tracker.md` section 12) and the guards of the owner's
log route (section 13).

**One-way-door rules.** KAgent never deletes or transitions a Jira issue (the backends have no such call: a test reads the sources), never
mirrors in bulk (one ticket per request, no "mirror all"), never writes in the background (no timer, task, hook or event starts a mirror),
and makes ONE issue per ticket, ever (16.4). Comments, attachments, the assignee, transitions, two-way sync and webhooks are not built.

### 16.1 The setting `tickets.jiraMirror` (protected)

```json
"tickets": {"jiraMirror": {"enabled": false, "project": "", "issueType": "Task"}}
```

| Key | Default | Rule |
|---|---|---|
| `tickets.jiraMirror.enabled` | `false` | The detail pane offers the mirror and the routes accept it. Off: every route of 16.3 but the read of the preview answers 403 `mirror_off`, and the pane shows a line where to switch it on. |
| `tickets.jiraMirror.project` | `""` | The Jira project key the issues are made in: `[A-Z][A-Z0-9]{1,9}`. Required while `enabled` is on. |
| `tickets.jiraMirror.issueType` | `"Task"` | The issue type's name: 1 to 60 characters, no control character. |

Typed with `deny_unknown_fields` (a typo fails loudly) and validated on load and on `PUT /api/settings`. PROTECTED: `tickets.jiraMirror` is
in `PROTECTED_KEYS` of the `settings` tool (the agent can neither switch it on nor change the project); `PUT /api/settings` is the owner's
route (an agent token is 403, a capture key never reaches `/api`). The owner sets it in Settings -> Time tracker -> Jira, card **Mirror tickets to
Jira** (beside Logging to Jira). Which Jira and which credential: `tracker.jira` (`time-tracker.md` section 12.3), unchanged.

### 16.2 What a ticket keeps

A field `jira` of the ticket, left out while there is none (an old file reads unchanged):

```json
"jira": {"state": "mirrored", "label": "kagent-ka-12-1f2e3d4c", "site": "https://example.atlassian.net", "project": "KA",
         "key": "KA-301", "url": "https://example.atlassian.net/browse/KA-301", "at": "...", "sentDigest": "..."}
```

- `state`: `creating` (the marker written BEFORE the first request to Jira) or `mirrored` (the issue is known: `key` and `url`).
- `label`: `kagent-<ticket key in lower case>-<8 random hex>`, made once with the marker and sent as the issue's label: the lookup of 16.4.
- `site`: where it was made (`time-tracker.md` 13.4: the origin and the context path of the REST address, so a Server at `https://h/jira`
  is not the one at `https://h/other`; no trailing slash, query or user); `url` is `<the address>/browse/<key>`, built from the
  setting and the key, never taken from an answer of Jira.
- `sentDigest`: the digest of what was last sent (16.2.1).

The field is never accepted from a body: `POST` and `PUT /api/tickets` are `deny_unknown_fields`, so `jira` in a body is 400. The `tickets`
tool neither reads nor writes it (its `list` shows no Jira key). Only the routes of 16.3 write it. Deleting the ticket leaves the Jira issue
as it is. The history gets `jira: mirrored as KA-301` and `jira: updated KA-301` (`by: owner`).

#### 16.2.1 What is sent

Made by the daemon, shown to the owner as it is, and sent as it is (the preview of `GET /api/tickets/:key/jira`):

- **summary**: the ticket's title.
- **description**: the ticket's description, then, when it has `doneWhen` lines, an empty line, `Done when:` and each line as `- <line>`.
  Nothing else: never the notes, the history, the links, the `context` (the piece of a conversation the daemon attached), a file's content
  or anything of a conversation. **Sent as plain text**, and the confirmation says so: Cloud gets an Atlassian document of plain paragraphs
  of text nodes (no link, mention or media node; markdown is not converted). Server and Data Center render a description as wiki markup
  (`[~user]` notifies, `!http://x/p.png!` loads an image, `[t|http://x]` links), so the text goes inside ONE `{noformat}` block; a
  `{noformat` in the text (any case) gets a space after its brace (`{ noformat`) so it cannot close the block. The block is taken off
  again when the issue is read (16.5). The summary is a plain field in Jira (never rendered as markup) and is sent as it is.
- **Hidden characters are taken out** first, before the secrets and the digest, so what is sent is what is shown: zero-width spaces and
  joiners, the marks and bidi controls (U+200B-200F, U+202A-202E, U+2060-2069, U+FEFF). The preview counts them (`hidden`) and the
  confirmation says "N hidden characters removed". A secret split by one is still found.
- **Secrets are taken out** of both before anything else: `kagent_core::secrets::scrub` (a marker with its value, a long key-like word
  becomes `[removed]`) and the daemon's token redactor (KAgent's API token). The preview says `removed: true` when something was taken
  out, and the owner sees the result: what he confirms is what is sent.
- **digest**: the first 16 hex of the sha-256 of project, issue type, summary and description (each followed by a zero byte). A confirm
  carries the digest it showed; the daemon makes the preview again and refuses another one (409 `changed`: the ticket or the setting
  changed since the owner read it).

### 16.3 The routes (the owner's only)

| Route | Body | Answer |
|---|---|---|
| GET `/api/tickets/:key/jira` | | `{enabled, project, issueType, site, backend, canWrite, why?, preview: {summary, description, digest, removed, hidden}, jira}`; `jira` is the stored record or `null`. No request to Jira. 404 unknown key |
| GET `/api/tickets/:key/jira/remote` | | Jira's issue now: `{key, summary, status, description, digest, ours}` (the digest of summary and description as read, for 16.5; `ours`: 16.5). 403 `mirror_off`, 409 `not_mirrored`, 409 `site_changed`, the errors of a Jira read (`time-tracker.md` 12.6) |
| POST `/api/tickets/:key/jira/create` | `{digest, site}` | the Ticket with `jira` |
| POST `/api/tickets/:key/jira/update` | `{digest, site, remoteDigest}` | the Ticket |

All four are under `guard_api` (owner token: an agent token 403 "this route is the owner's", a capture key 401). They are not on
`/api/agent/*`, the MCP door of KAgent, a tool, a task, a hook, the Telegram bot or voice. The two POSTs are checked in this order; the first
failure answers and nothing is sent to Jira:

1. The `Origin` header is KAgent's own page (`log_http::from_the_window`, as the log route): else 403 `not_the_window`.
2. `tickets.jiraMirror.enabled`: else 403 `mirror_off`. The body is `deny_unknown_fields`: else 400.
3. The ticket exists: else 404. A Jira backend is connected: else 409 `jira_not_configured`. It can write an issue (16.6: REST only): else
   409 `unsupported` "this backend cannot: create or edit an issue (use REST)".
4. `site` equals the target in use now: else 409 `site_changed`.
5. **One at a time per ticket**: a second request for the same ticket while one runs is 409 `busy` (a double click, two windows).
6. `create`: the ticket has no `jira` in state `mirrored`: else 409 `already_mirrored` (with the key). `update`: it has one, made on this
   site: else 409 `not_mirrored` / `site_changed`.
7. `digest` equals the digest of the preview made now: else 409 `changed`.
8. `update` only: Jira's summary and description are read now; their digest equals `remoteDigest` (the difference the owner read): else
   409 `remote_changed` "the issue changed in Jira since you looked; look again".
9. `update` only: the issue is the ticket's own: it carries the record's label, its key and the record are of the configured project, and
   its key is the record's: else 409 `not_ours` (a ticket file edited by hand to point at another issue, a label taken off in Jira, the
   project setting changed). Nothing is written.

Every success and failure after step 8, and a `not_ours`, goes to the audit log (kind `change`, session `owner`): `{via: "owner window", action:
"jira_create"|"jira_update", ticket, issue?, site, result}`, never the summary or the description.

### 16.4 One issue per ticket, ever

A create, after the checks of 16.3:

1. The marker: when the ticket has no `jira`, the daemon writes `{state: "creating", label, site, project, at}` to the ticket's file
   (atomic, under the store's lock) BEFORE any request. When a marker is already there (an earlier try that did not finish), its label is
   kept.
2. The lookup: a search for `project = "<project>" AND labels = "<label>"`, and only a key of that project is taken (an issue of another
   project with the label is never the ticket's). An issue found is the ticket's issue: nothing is created.
3. Else the issue is created with that label. When the create fails in a way that may have written (no answer, a timeout, a 5xx, an
   answer that cannot be read), the lookup runs once more; found: it is taken.
4. The record becomes `mirrored` with the key and the URL, and the history says so.

So a second Confirm (step 5 of 16.3, then `already_mirrored`), two windows at once (`busy`), a retry after a timeout (the marker's label is
found) and a daemon restart between the create and the record (the marker survives on disk) make one issue. **Known limit**: Jira's search
index may lag a few seconds behind a create; a retry within that window could miss the label and create a second issue. The window then
shows the key of the second and the label shows both in Jira. Not verified against a real Jira.

### 16.5 Update and Refresh

- **Update in Jira** (a mirrored ticket): the pane reads `GET .../jira/remote`, shows Jira's summary and description beside the ones that
  will be sent, each part marked "same" or "changes" (the lines that differ are marked), and one **Confirm**. Confirm sends `{digest, site,
  remoteDigest}`; the daemon checks the issue is the ticket's own (16.3 step 9) and pushes summary and description only (never the
  labels, the type, the status). Nothing else changes in Jira.
- **Refresh** reads `GET .../jira/remote` and SHOWS the issue's status and summary next to the ticket ("In Jira: In Progress, <summary>").
  It never changes the ticket: no field, no note, no history line, no `ticketChanged`. Nothing is stored. When the issue is not the
  ticket's own (`ours: false`) it says so: "KAgent will not update it".

### 16.6 The backends

The trait `Backend` (`time-tracker.md` 12.1) gains three operations; the hub hands them out only inside a `Mirror` (like the `Logbook` of
section 13.2). **Only `tickets::jira` can get one, by structure**: `Hub::mirror` takes a `tickets::jira::Pass` whose field is private to
that module tree, the work (`ops.rs`: `Env`, the requests, `MirrorError`, `Tickets::jira_*`) is `pub(super)` there and only its `http.rs`
(the owner's four routes) is public. The source walks of the tests are a second line (method calls and receiver-less paths):

| Operation | REST (Cloud `/rest/api/3`, Server `/rest/api/2`) | MCP | acli |
|---|---|---|---|
| `get_issue(key)` -> `{key, summary, status, description, labels}` | GET `/issue/KEY?fields=summary,status,description,labels` (Server: the `{noformat}` block of 16.2.1 taken off) | `getJiraIssue` with `description` and `labels` in the fields | `jira workitem view KEY --fields key,summary,status,description,labels --json` |
| `create_issue({project, issueType, summary, description, label})` -> key | POST `/issue` `{"fields": {"project": {"key"}, "issuetype": {"name"}, "summary", "description", "labels": [label]}}`, answer `{id, key, self}` | `Unsupported` | `Unsupported` |
| `update_issue(key, summary, description)` | PUT `/issue/KEY` `{"fields": {"summary", "description"}}`, answer 204 | `Unsupported` | `Unsupported` |
| `find_label(project, label)` -> key | the search of 12.2 with JQL `project = "<P>" AND labels = "<label>" ORDER BY key ASC`, keys of `<P>` only | the search | the search |

The MCP server's and acli's names for creating and editing an issue are not in the repository and are not guessed: those two backends
answer "this backend cannot: create or edit an issue (use REST)". Reading works on all three. Every request shape above is "from
documentation, not recorded" (not verified against a real Jira). There is no delete and no transition of an issue in any backend.

**A model with an Atlassian MCP tool** (`mcp-client.md`) can still ask to create or edit an issue through that tool, behind its normal
permission card: that is the owner's own server and this item adds no blanket refusal (the worklog refusal of `time-tracker.md` 13.2.1
stays as it is). What is closed: KAgent's own mirror (its routes, the `Mirror`, the backends' issue writes) cannot be reached by a model,
a tool, a subagent, a task, a hook, the Telegram bot, voice or an agent token.

### 16.7 Text from Jira is data

The summary, the status, the description and every error text from Jira are untrusted: cut (summary 300, status 60, description 4000
characters, at most 50 labels), shown as text only (React text, never markdown, never HTML, never a link but the URL KAgent built itself), never put in a
prompt, a note or a tool result. An error never carries the credential, a header or a response body (`time-tracker.md` 12.1).

### 16.8 The pane

On the detail pane, a block **Jira** under the title:

- Mirror off: "Mirroring to Jira is off: Settings -> Time tracker -> Jira -> Mirror tickets to Jira." and no button.
- No backend, or a backend that cannot write: its words, no button that writes.
- Not mirrored: **Mirror to Jira**. It opens the confirmation: the target (site), the project, the type, the summary and the description
  exactly as the daemon will send them (and "Secrets were taken out" when `removed`, "N hidden characters removed" when `hidden`, and
  "Sent as plain text"), **Confirm** and **Cancel**.
- Mirrored: the key as a link (the stored `url`, `rel="noopener noreferrer"`), **Update in Jira** (the difference, then Confirm) and
  **Refresh** (the issue's status and summary as text). The difference of Update compares the lines in order (the longest common run):
  a line that only moved is a change.
- A marker `creating` left from an earlier try: "A mirror did not finish: Confirm looks for its issue first" and the same confirmation.

**The desktop guard covers Confirm**: the confirmation tells the daemon it is open (`POST /api/time/review/confirm {id, open}`, the
same per-opener flag as the review, `time-tracker.md` 13.7.1) and Confirm is enabled only after the daemon took the word and for 110 s
after its last answer; the word is said again every 60 s and taken back when it closes. While it is open the desktop tools refuse input
they cannot place. Each confirmation, and each switch of its action, is a new word with its own id (the review's too).

**What Confirm sends is what the confirmation showed when it opened**: the preview, the target, the project, the type and, for Update,
Jira's side are kept when it opens, and Confirm sends their digests. When the ticket changes while it is open (a model's `tickets update`,
another window, the owner's own edit) or a new preview differs, the confirmation closes: its Confirm is gone, its word is taken back,
nothing is sent, and the pane says "The ticket changed while the confirmation was open: nothing was sent. Look at it again." The daemon
refuses a stale digest as well (409 `changed`).

### 16.9 Tests

Rust (`tickets/jira/tests*.rs`, the fake Jira of `tracker/jira/fake*.rs`, no network): the setting off by default and refused when off,
protected, typos fail; the preview holds only the ticket's text, secrets taken out; a body with `jira` is 400; a double Confirm, two at once
and a retry after a lost answer make one issue (the fake writes and loses the answer); the marker survives and its label is found; update
needs the digest the owner saw and Jira's digest; refresh changes nothing; a hostile summary from the fake is cut and stays text; MCP and
acli answer unsupported; no delete or transition call exists and the issue writes have one caller (a source walk, and the structure of
16.6 checked); Server gets the description in a `{noformat}` block it cannot close, Cloud text nodes only; hidden characters are taken out
before the digest and counted; the label lookup is of the project; an update of an issue that is not the ticket's own (no label, another
project, a file edited by hand, a changed project setting) is 409 `not_ours` and writes nothing; another context path is another site.
Through the real daemon
(`crates/kagentd/tests/mirror_route.rs`): no `Origin`, a foreign `Origin`, an agent token, a capture key and the setting off are refused and
the fake Jira saw nothing; an old digest after a change of the ticket is 409 `changed`; the owner's click makes one issue and a second
click makes none. Web: `scripts/test-tickets-jira-web.py`
(the block's states, the confirmation shows exactly what is sent, Confirm waits for the flag, a change of the ticket while it is open
closes it and sends nothing, hidden characters and plain text are said, the diff of Update in order, Refresh changes nothing and says when
the issue is not the ticket's, hostile text from Jira is inert, dark and light); `scripts/test-time-log-web.py` (a new id per action).
