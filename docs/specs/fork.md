# Spec: fork a conversation, edit a sent message (v0.0.3)

Owner's words: "fork conversation, or edit a previously sent message and rewrite history if not happy with the response. ZCode has
this implemented, but we add a feature on top that asks you to name the forked conversation before doing it." Plan:
`plans/fork-and-edit.md` (not committed). Read with `sidebar.md` (the list), `api.md` section 6 (sessions), `config.md` section 11
(the session meta) and `shell.md` section 5 (rename, archive).

## 1. The two actions and the name

1. **Fork from here.** A button on any message of the open conversation. A new conversation is made that holds the history up to
   and including that message; the original is not changed. The new one opens.
2. **Edit.** A button on any message the owner sent (a typed or a spoken one; not a daemon note, not a report of an agent). The
   text goes into the composer, which shows the line "Editing a message" with a Cancel. On Send, the conversation goes on from
   that point: a new conversation holds the history **before** that message, the new text is sent in it, and a new answer follows.
   The old conversation stays whole and is renamed "<title> (before edit)". Nothing is rewritten in place and nothing is lost.
3. **A name first** (KAgent's addition to ZCode). Before the daemon is asked, a small dialog asks for the name of the new
   conversation. Proposal: "<title> (fork)" for a fork; the first six words of the new text for an edit. Enter accepts, Escape
   cancels and nothing is made (for an edit the composer keeps the text and the editing state). The name is one line of 1 to 120
   characters, as a title (`shell.md` section 5); an empty name is not accepted (the Fork button stays disabled).

No voice trigger in this version: the actions are in the chat window only.

## 2. What a fork is

A normal chat conversation (`origin: chat`), or a conversation of origin `mail` when the original is one (see "Text from outside"
below), with these differences from the original:

| Field of the meta | In the fork |
|---|---|
| messages | the copy of the stored messages `0..=n` (fork) or `0..n` (edit), see 3 |
| `origin` | `mail` when the original's is `mail`; `chat` for every other original that can be forked |
| `title` | the name from the dialog; `renamed: true` (the automatic titles never replace it) |
| `forkedFrom` | `{session, title, messageIndex}`: the original, its title when the fork was made, and the index of the message (the first not copied, for an edit) |
| `project`, `model`, `reasoningLevel` | copied: the fork is under the same project provider rule as the original (`project-rules`: the rule is found by the folder and the model, so copying both keeps it) |
| `pinned`, `archived`, `recordForTests` | off |
| `todo`, `planning`, `approvedPlan`, `task` | empty / off / none: the fork starts without a todo list, a plan or a task file |
| allowances | none: "allow for this conversation" is kept by the permission engine under the conversation's id, so a new id has none; it is not copied |
| `lastTurn`, `tokens`, `parent` | none |
| `summary`, `summaryUpto` | copied only when the summary covers no more than the copied messages (`summaryUpto <= copied`); else dropped, the stored messages are all there |
| `imported` | copied (the history still came from that tool) |

The images and the artifacts of the original (`<id>.images/`, `<id>.artifacts/`) are copied as files, so the references in the
copied messages still open. Nothing else is copied.

- **Text from outside stays marked.** The answers in a mailbox watch's conversation (origin `mail`, `mail-watch.md` section 8) hold a
  stranger's words, and what guards against them hangs on the origin: addresses are text that cannot be clicked, a root action is
  refused (`priv-ops.md` section 8), and the spending and media rules of unattended work hold. The copy has the same words, so a fork
  and an edit keep the origin `mail`, and so does a fork of that fork. It is kept whatever the cut is: no rule looks at which messages
  were copied. The fork is not the watch's own conversation: the watch finds that one by its id (`mail-watch.md` section 8), so new
  mail never lands in a fork.
- **Tool results are history.** Nothing in the copied messages is run again, and what the original changed on the machine is not
  undone by a fork or an edit. The fork's first turn is told nothing about it beyond the messages; the owner knows.
- **The cut keeps a step whole.** When the message at `n` is an assistant message with tool calls, or a tool result, the cut moves
  forward over the tool results that follow, so no call is left without its result.
- **Edit** needs the message at `n` to be the owner's: `role: user` and `via` text or voice. 400 otherwise.

## 3. The route (`api.md` section 6)

`POST /api/sessions/:id/fork`, owner's token, body `{messageIndex, name, edit?}` (`deny_unknown_fields`):

- `messageIndex`: the zero-based index of the message in the stored messages (what `GET /api/sessions/:id` returns; there is no
  message id).
- `name`: the title of the new conversation (one line, 1 to 120 characters).
- `edit`: true for an edit.

Answer 201 `{session: <meta of the new conversation>, original: <meta of the original>}`. For a fork the original is unchanged
(its meta and its messages are byte for byte the same); for an edit its title is "<title> (before edit)" (cut so the whole title
is at most 120 characters, the part before the suffix) and `renamed` is true.

Refusals (nothing is made, nothing is changed):

| Status | When |
|---|---|
| 400 | the body has another shape, the name is empty or longer than 120, `messageIndex` is not a message, `edit` on a message that is not the owner's |
| 404 | no such session |
| 409 | the conversation runs or a subagent of it runs; an approval of it waits; the session is a subagent's, a workflow run's or a coding agent's |

The copy is made by the daemon (`kagentd/src/fork_api.rs`, `kagent_core::session::fork`), never by a model. The audit log gets one
`change` line with the original as the session: `{action: "fork", session, messageIndex, newId, edit}`. No text of a message is
in it. The event `sessionMetaChanged` goes out for the original when it was renamed, and `sessionUpdated` for the new one, so the
other windows list it.

## 4. The window

- **The buttons** (`components/fork/MessageActions.tsx`): on hover and on focus of a bubble of the owner or of the assistant
  (not a tool card, a daemon note or a report of an agent), a row of two icon buttons at the top right of the bubble: "Fork from
  here" and, on the owner's own, "Edit". They are disabled, with a `title` that says why, while the conversation runs ("Wait for
  the turn to end or stop it"), while an approval waits, and they are not drawn in a subagent's or coding agent's session.
- **The dialog** (`components/fork/NameDialog.tsx`): a modal (`role="dialog"`, labelled), one text field filled with the proposal
  and selected, buttons "Fork" and "Cancel". Enter in the field accepts, Escape cancels, a click outside cancels. The house style
  of the other dialogs (`sidebar/RecordDialog.tsx`).
- **Fork from here:** the dialog, then the call; the new conversation opens. A refusal shows as a notice with the daemon's words.
- **Edit:** the composer is filled with the text (its images are not carried: the new message has the text only; the original
  keeps them) and shows "Editing a message" with a Cancel above the box. Send opens the dialog; Enter makes the fork with
  `edit: true`, opens the new conversation and sends the text there as a normal message. If the send is refused the text comes back
  to the composer of the new conversation.
- **The link:** a conversation with `forkedFrom` shows the line "forked from <title>" (the original's current title when it is
  still listed, else the stored one) at the top of the transcript and as the second line of its row in the side menu; a click on
  it opens the original when it exists.
- **Forks under the original:** see `sidebar.md` section 5.3, "Forks".

## 5. Tests

- `crates/kagentd/src/fork_api/tests.rs`: history copied up to and including the message; the original unchanged; the allowances,
  the todo list, the plan and the pin not copied; folder and model carried, so the project rule applies; the step kept whole; a
  summary dropped when it covers more; images copied; the fork, the edit and the fork of a fork of a `mail` conversation stay `mail`; refusal while a turn runs, while an approval waits, in a subagent's and a
  coder session; edit keeps the original as "(before edit)", needs an owner's message; the audit line.
- `crates/kagent-core`: the origin for each kind of original (`session/fork/tests.rs`); a root action is refused in the fork of a `mail`
  conversation (`tools/root_tests.rs`). `crates/kagentd/src/mailwatch/tests/live.rs`: new mail does not land in a fork.
- `scripts/test-mail-watch-web.py`: a `mail` conversation forked by the real test daemon is drawn without a link, a frame or a diagram.
- `scripts/test-fork-web.py` (against a fresh `web/dist`): the buttons, the dialog (prefill, Enter, Escape), the linked title and
  the indented row.
- Not verified here: a fork of a conversation with a live voice session.

## 6. Files

```
crates/kagent-core/src/session/fork.rs    the copy: meta of the fork, the cut, the files
crates/kagentd/src/fork_api.rs            the rules, the route, the audit line
web/src/components/fork/                  MessageActions.tsx, NameDialog.tsx, fork.ts, fork.css
```
