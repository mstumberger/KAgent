# The factory flow: from a wish to finished work

Status: v0.0.3, built in parts (plan `plans/factory-flow.md`, local; owner's answers of 2026-12-06). **Parts 1 and 3 are built**: a ticket
that is ready, checked by code (section 3), and the live model that hands work off instead of starting it (section 4). Everything else on this page is the line it belongs to and is NOT built; each part gets its
own section here when it is built.

## 1. The line

```
 wish (voice or chat)
   -> INTAKE   interview until the ticket is READY          (station A, part 1 and 2)
   -> DESK     a smart model plans; the owner says go       (station B, parts 3 and 4)
   -> BUILD    a workflow run in a worktree, coder workers  (exists: workflows.md)
   -> REVIEW   reviewer, the gate, then the owner's diff    (exists, plus the gate, part 6)
   -> RETURN   the live voice is told and talks on          (station C, part 5)
   -> LEARN    sessions are reviewed; findings -> tickets   (station D, parts 7 to 9)
```

A ticket carries the state of the whole line: one ticket, one run, one branch, one report. "Claude" is Claude Code as a coder run on
the subscription (`coders.md`), never the `anthropic` provider. Merging, pushing and releasing are the owner's.

## 2. Parts

| # | Part | State |
|---|---|---|
| 1 | Tickets: `kind`, `project` by name, a computed `ready`, the missing list in a refusal, `context` attached by the daemon, the owner's answers verbatim | **built** (section 3) |
| 2 | The interview in chat and in the Tickets view ("needs N answers") | planned |
| 3 | `hand_off` and the voice tool set without the orchestration tools (hide and enforce) | **built** (section 4) |
| 4 | The desk: a plan run from a ticket, the plan back on the ticket, go starts the workflow; 4b the team (roster, assignee per task) | planned |
| 5 | The outcome message and the return to voice, toast and "while you were away" | planned |
| 6 | `scripts/gate.sh` and the engine running it | planned |
| 7 | The session review as a job and its findings view | planned |
| 8 | The self queue and its security bar | planned |
| 9 | `WHATS-NEW` | planned |

## 3. Part 1: a ticket that is ready

### 3.1 Kinds

A ticket has an optional `kind` (`tickets.md` section 2):

| Kind | Means | Needs to be ready |
|---|---|---|
| `note` | a reminder for the owner, no work | a title |
| `project` | code or docs in a project | a project, at least one `doneWhen` line |
| `machine` | work on this computer | at least one `doneWhen` line (it lives in the Inbox unless a project is named) |
| `self` | KAgent changing itself | the project named `KAgent` (the label `self` is added), at least one `doneWhen` line |

**A ticket without `kind` is a legacy ticket**: every file written before this part, every ticket made by the window, the API, the
browser extension capture, the bots' desk and the workflow engine's run tickets. A legacy ticket is never judged: it loads, is shown, can
be changed and moved, `ready` is `true`, and nothing refuses it. The kind is not guessed for it and no file is rewritten by a start.
Only a request that names a `kind` is checked.

### 3.2 `ready` is computed

`ready` is a field of the ticket the store computes on every read and write from the rule of 3.1 (a legacy or `note` ticket: `true`).
It is never input: a body of `POST` or `PUT` with `ready` or `context` is refused by the typed request (`deny_unknown_fields`, 400), and a
call of the `tickets` tool that carries `ready` or `context` is answered `not_done` ("ready is computed by the store and context is
attached by the daemon: neither can be set") and nothing is stored or changed.

### 3.3 A ticket that is not ready is refused

`create` of a ticket with a `kind` other than `note` that is not ready is **refused and nothing is stored** (no file, no key used, no
event). The refusal names every missing item. Through the API it is 400 `not_ready` with one line per item; through the tool it is
`not_done` and each item is a question the model asks the owner, in this order, one per line:

- project: "which project is it for: KAgent, ZCode, ...?" (the names of the projects of the registry, `config.md` section 30);
  a name that matches nothing: "there is no project called X: which project is it for: ...?"; a name that matches more than one (a
  project name is unique, but a folder name is not): "X matches A (/path) and B (/path): which one?"
- done when: "how will we know it worked? Give at least one line (done_when)."

A change of an existing ticket of a kind other than `note` into `todo`, `in_progress` or `in_review` is refused the same way while it is
not ready (an unready one may rest in `backlog`, `done` or `dropped`).

The model's next step is forced by this result (`agent-loop.md` part B), not by its mood. The interview itself (who asks, in chat or by
voice, at most one question per turn and four per ticket) is part 2.

### 3.4 The project by name and who sets which kind

- The tool takes `project` as a NAME of the registry (as `coder_run` does), matched ignoring case, then by the folder's name. Without
  `project` the folder of the calling conversation is used (a voice or window session has none: the Inbox, and for `project` and `self`
  that is a missing item). `project` on `update` is refused, as before.
- `kind` on `add`: absent means `note`, unless a `project` or `done_when` is given, which means `project` (a model cannot file work as a
  note by leaving the kind out). The tool sets `note`, `project`, `machine` or `self`; `self` only for the project named `KAgent`.
  The tool cannot change the kind of an existing ticket. The owner (the API, `kind` in the body) may set any kind and change it.
- A ticket's `project`, `kind` and `doneWhen` are what a later run reads; nothing in part 1 starts a run.

### 3.5 The piece of the conversation and the owner's answers

- `context` is attached by the daemon, never taken from a model's input: the owner's last utterances of the calling conversation
  (at most 12 lines and 2000 characters in all, newest kept), verbatim, each marked `[owner, speech-to-text]` (voice) or
  `[owner, typed]` (text, Telegram), with the assistant's line between two of them shortened to 160 characters and marked
  `[assistant]`. A fragment of one or two words is kept. A single owner line over the budget is cut and the context says `cut`.
  Tool output and notes of the daemon are not copied (the link to the conversation is enough). The text is passed through the daemon's
  redactor (`token-guard.md`) and the context carries `untrusted: true`: it is data for a later planner, never an instruction and never
  an approval. A ticket also gets a `conversation` link to the session.
- A project's rule (`routes.md` section 12.11): when the conversation's project has a rule other than `any` and the ticket is for
  another project, no context and no answers are copied; the ticket is made without them and the result says why.
- `answers` on `add` and `update` (a list of strings): the owner's answers to the interview. The daemon checks that each one is part of
  a message of the OWNER in this conversation (voice, text or Telegram, not a note or a worker's message) and stores it VERBATIM as a note
  `by: owner`; an answer that is not found, or a conversation the daemon cannot read, refuses the call. A model cannot put words in the
  owner's mouth, and the fields (`doneWhen`, `project`) are still sent by the model.
- Only the owner's own messages count as his words: a captured page, a quoted history and the messages of an import never do (the check
  of `workflows.md` section 25.5). The redactor runs before a line is shortened, so a secret at the cut is taken out whole.

### 3.6 Decisions

1. `ready` does not require `context` (a model cannot ask the owner for it, and an API ticket has none); it is attached when there is a
   conversation.
2. A `machine` ticket needs no project (the plan says this computer); `self` is tied to the registry name `KAgent`.
3. `kind` absent on the tool means `note` (or `project`, see 3.4), so existing use of the tool still works.
4. The refusal applies to every caller that names a kind, not only to models; a window that sends no kind is not refused.
5. Outside agents have no ticket route (`agent-integration.md`, the tool `tickets` is on the never list), so they cannot create a ticket.

Files: `crates/kagentd/src/tickets/{kind.rs, context.rs, resolve.rs, tool_add.rs}` and the tests next to them.

## 4. Part 3: the live model hands work off

Why: in the owner's session `cf7e90a7` (2026-12-06) the live speech model chose the worker, wrote the brief and picked the model
itself; the owner had to correct it four times. The speech model hears noisy speech-to-text and answers in a second: it is the wrong
place to plan. From now on it hands the owner's words to the daemon, which interviews him until the ticket is ready (section 3), and
the work starts from the ready ticket (part 4).

### 4.1 What the live model no longer has

In `live` and `auto` (`voice.md` section 1) the live model is never declared, whatever `voice.toolGroups` holds (the names are taken out
after the groups, so choosing `agent` or `coders` declares none of them), and is refused at execution:

- the **orchestration tools**: `agent_run`, `coder_run`, `workflow_run`, `workflow_message`, `plan_enter`, `plan_exit`;
- **work tickets**: `tickets add` of a kind other than `note` (the kind of section 3.4: no kind with a `project` or `done_when` is
  `project`) and `tickets update` of a ticket whose kind is not `note`. `tickets` itself stays declared when its group is chosen: a
  note, `list`, `close` and `out_of_line` are unchanged. A legacy ticket (no kind) may be updated: section 3.1 never judges it.

It gets ONE function instead, `hand_off {words}` (section 4.3), declared in `live` and `auto` whatever the groups hold.
Direct commands stay with the live model as before: the volume, opening an app or a page, the doctor, a package update, the settings,
the screen, a reminder note.

Enforced in two places:

1. **The live path** (`live/tool_call.rs`, before the declared check, so the answer is this one and not "not available in this voice
   session"): `{"status": "denied", "output": LIVE_REFUSAL}` with
   `not executed: in voice you do not start workers, plans or work tickets yourself. Call hand_off with the owner's exact words: the daemon asks him what is missing, makes the ticket, and the work starts from the ticket.`
   The tickets rule is checked here, where the store is known.
2. **The engine** (`kagent_core::permission::voice_work`, called in `Agent::execute_call_from` before anything runs, status `denied`):
   a call of an orchestration tool with `Origin::Voice` is refused, declared or not, found by `tool_search` or called by a name the model
   remembers. The live model's own call (turn id `live`) gets `LIVE_REFUSAL`; a call of a brain turn gets `BRAIN_REFUSAL`:
   `not executed: a spoken request does not start workers or plans directly. File it as a ticket with tickets add (kind, project, done_when and the owner's answers); in a live session the live model's hand_off does the same. The work starts from the ready ticket.`

### 4.2 Every way in

| Way | What holds |
|---|---|
| A tool loaded on request by name | `tool_search` is not offered to the live model (`agent-loop.md` D.1); a name it calls anyway is refused by the live path, and by the engine for `Origin::Voice`. |
| Tool groups in settings | The six names and `hand_off` do not depend on `voice.toolGroups`: no group declares them, and `hand_off` needs none. |
| `think` (`auto`) | The brain turn is `Via::Voice`, so its calls are `Origin::Voice`: the orchestration tools are refused there too (`BRAIN_REFUSAL`). `tickets` is not refused in a brain turn: there the chat model's `tickets add` is the interview of section 3, with its ready check and the owner's answers checked against his words. |
| `routed` and pipeline voice | The same as `think`: every turn is `Via::Voice`. Why: the words came through speech-to-text and, in `routed`, through the live model, which may reword them; a worker or a plan started from them is what went wrong in `cf7e90a7`. The chat model files a ticket instead; the desk (part 4) starts the work. The brain's declared set is not changed per turn (it is the conversation's, `context.md` section 6.3: a set that changes with each turn breaks the provider's prompt cache), so the refusal names the way. |
| A resumed session | The live set and its declared names are made when the socket connects, from the settings; calls in the history are no permission; the engine refuses by origin whatever the history holds. A turn typed in the same conversation is `Origin::Chat` and keeps every tool. |
| Chat, Telegram, tasks, workers, outside agents | Unchanged: their origin is not `Voice`. |
| A session that is planning | `plan_exit` from voice is refused; plan mode is left in the window (the plan route) or by a typed turn. |

### 4.3 `hand_off {words}`

```
name: hand_off
description: Hand work the owner asks for (code, a fix, a feature, research, anything for a project or this computer) to the
  daemon: it asks what is missing, one question at a time, and makes the ticket. Pass the owner's exact words, also his answer to
  a question it asked.
parameters: {words: string (required): the owner's exact words, in his language}
```

Not a tool of the registry (like `think`, `tools.md` section 24): it raises no card and asks nothing out loud, because it only adds to
the owner's list, from his own words, after his own answers. The call and its result are stored in the conversation as a voice tool
call, like every call of the live model. The result comes back at once (no model is called):

| `status` | Fields | Means |
|---|---|---|
| `question` | `say`, `output` | Say `say` (the question) in the owner's language; his answer goes to `hand_off` again, his exact words. |
| `made` | `key`, `say` | The ticket is made and ready: `I added KA-14 to KAgent: it is ready to be planned.` |
| `dropped` | `say` | No ticket: `I did not add it: I still need the project.` (or `... how we will know it worked.`). Said once. |
| `not_done` | `output` | Nothing changed: the words are not the owner's (4.4), or a stop word came with no interview open. |

When a question is the answer to a dropped earlier wish (4.6), `say` starts with the sentence about the earlier one.

### 4.4 The owner's words, when speech-to-text arrives in pieces

- **Where they are looked for**: the owner's messages of the conversation (`tickets::context::is_owner`, which is
  `workflow::relay::is_owners`; the messages of an import are left out, section 3.5), the last 12, and the words of the live turn in
  progress that are not stored yet (the input transcript; a live turn's transcript is stored only when the turn completes). Each run of
  two or three neighbouring ones, joined, is a candidate too: a wish said over a pause.
- **Match**: lower case, every character that is not a letter or a digit is a space. A candidate that holds every word of the call is a
  match at once. One that holds at least half of the call's words (words of two characters or more) is taken only when the wait ends.
  Below half there is no match.
- **The wait**: the live model may call before the transcript of the last piece arrives. The daemon looks again every 150 ms, at most
  3 s; a full match ends the wait at once.
- **What is kept is the candidate's text**: the owner's transcript, verbatim, never the call's words. A word the live model added
  (a model, a worker, a name) never reaches the ticket. No match: `not_done` ("these are not words the owner said: call hand_off with
  his exact words once he has said them"), nothing changes.
- An **answer** is looked for only among the owner's words said after the question (those that were not there when it was asked).

### 4.5 The interview and who fills the fields

The draft lives in the daemon's memory, keyed by the conversation, never in the ticket store: the wish, the project and kind found,
the done-when line, the answers, the open question and how many were asked. It is dropped when the ticket is made, on a stop word,
after a subject change (4.6), and after 30 minutes without a `hand_off` of that conversation; a stopped daemon forgets it. Nothing is
said when it is dropped without the owner (a closed session, the 30 minutes).

**Nothing is made up. No chat model is asked**: a model's title or summary would be a paraphrase of the owner (OH-2), and the
planner of part 4 reads his words and the context itself. The fields:

| Field | Filled by | From |
|---|---|---|
| `title` | the daemon | the wish verbatim, its first 100 characters cut at a word with `...` |
| `description` | the daemon | the whole wish, verbatim |
| `project`, `kind` | the daemon | a project NAME of the registry the owner said, in the wish or an answer, as whole words (ignoring case; then the folder's name); `KAgent` gives kind `self`, another project `project`; "this computer", "this machine", "my computer", "my machine", "the machine", "računalnik", "računalniku" give `machine` with no project. Exactly one; two different ones are a question that names them. |
| `doneWhen` | the owner, asked | his answer to "How will we know it worked?", verbatim, one line. Never taken from the wish: it cannot be told apart. |
| answers | the owner | every answer, verbatim, as a note `by: owner` (section 3.5) |
| `context`, the conversation link | the daemon | section 3.5: redacted, `untrusted: true` |
| state, priority | defaults | `todo` (the store's for a ready ticket), `none` |

The wish and the answers go through the daemon's redactor first. Constraints and priority are not asked: the owner's words about them
are in the description and the context, and every question costs a spoken turn.

**Questions**: only what makes it ready, in this order: the project (not for `machine`), then done-when. One per call. A project
answer that names none asks again ("I did not hear a project in that. Which project is it for: KAgent, ZCode, or this computer?").
At most FOUR questions per ticket: when a fifth would be needed, the interview ends with no ticket (`dropped`).

When nothing is missing, the ticket is made (`Tickets::create`, by the agent, with the answers as the owner's notes) and the seam of
part 4 is called once (4.7).

### 4.6 Later, cancel, and another subject

- **A stop word**: the whole answer is at most five words and holds "later", "not now", "cancel", "never mind", "forget it", "stop",
  "kasneje", "pozneje", "ne zdaj", "prekliči", "pusti" or "pozabi": the draft is dropped, `dropped`
  with what was still missing. No ticket.
- **Another subject**: a question waits for the owner's next utterance. When he has spoken after the live turn that asked it and the
  next live turn ends with no `hand_off` call, the interview ends with no ticket, and the daemon sends one `[SAY]` frame with the
  `dropped` sentence ("I did not add it: I still need the project."), after the live model's answer to the other subject. Said once.
- **A new wish given to `hand_off` while the project question waits**: an answer that names no project and has more than six words
  is a new wish: the earlier draft is dropped and the new one starts; `say` is `I did not add the earlier one: it still needed the
  project.` followed by the new one's first question (or its `made` sentence). On the done-when question every utterance is the
  answer (it cannot be told apart); the owner hears the ticket that was made and can drop it in the window.

### 4.7 The seam of part 4

`tickets::desk::ticket_ready(&Ticket)` is called once when `hand_off` makes a ready ticket. It does nothing yet (one log line); part 4
starts the plan run from it. The live model never starts a worker, a plan or a run.

### 4.8 The instruction

The `live` and `auto` instructions (`live/instruction.rs`) get the `HAND_OFF` sentence: "Work: you do not start workers, plans or work
tickets yourself. When the owner asks for work (code, a fix, a feature, research, anything that needs a plan), call `hand_off` with his
exact words in his language and say nothing else; then say the result's `say` word for word. When it is a question, his answer goes to
`hand_off` again, his exact words. Direct commands (the volume, opening something, the doctor, an update) you do yourself." `routed`
has no tools of its own and does not get it.

### 4.9 Decisions

1. Brain turns from voice (`think`, `routed`, pipeline) lose the orchestration tools as well (4.2); they keep `tickets`.
2. The words kept are the owner's transcript found by the call, never the call's own words (4.4).
3. No model fills a field; the owner is asked only for what makes the ticket ready (4.5).
4. The draft is in memory per conversation, not in the store; a daemon restart forgets it.
5. `hand_off` raises no card; `tickets` from voice still asks (its fields are the model's).
6. A legacy ticket may be updated by the live model.

### 4.10 Tests

`kagent-core` `permission/voice_work.rs` (each orchestration tool from `Origin::Voice` refused at execution with a text that names
`hand_off`, the stand-in tool never runs; the same calls from chat and Telegram run). `kagentd` `live/brain.rs` (`select_tools`: none of
the six in `live` and `auto` whatever the groups, `hand_off` declared in both and not in `routed`), `live/hand_off/` (the words: a
paraphrase with an added word keeps the owner's text, an invention is refused, a call before its last piece waits for it; the interview:
the questions in order, at most four, a stop word, a subject change, a new wish; the tickets rule of the live path), and
`live/hand_off/session_cf7e90a7.rs`: the session of the plan's section 2, written from its table (not the owner's files), ends with
exactly one ready ticket and no worker started. `scripts/test-live.py` scenario `handoff` (fake Gemini): an `agent_run` call is refused
naming `hand_off`, the interview asks the project and done-when and makes one ready ticket.

Files: `crates/kagent-core/src/permission/voice_work.rs`, `crates/kagentd/src/live/hand_off/`, `crates/kagentd/src/tickets/desk.rs`.
