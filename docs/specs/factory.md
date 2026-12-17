# The factory flow: from a wish to finished work

Status: v0.0.3, built in parts (plan `plans/factory-flow.md`, local; owner's answers of 2026-12-06). **Only part 1 is built**: a ticket
that is ready, checked by code (section 3). Everything else on this page is the line it belongs to and is NOT built; each part gets its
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
| 3 | `hand_off` and the voice tool set without the orchestration tools (hide and enforce) | planned |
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
