# Session goal

Status: **parts G1 and G2 are built** (the stored goal, the driver, `goal_end`, the routes, the audit records, the restart; the window's
`/goal` and the strip above the composer; tested with a model of the tests' own and a mocked daemon only). Section 14 names the parts and
section 15 what is open.

Related: `agent-loop.md` (a turn, its limit, the owner's Stop), `spend.md` section 4 (unattended work never asks and never waits),
`routes.md` section 6.2 (the reserve for unattended work), `automations.md` (a task's policy `deny` for cards), `plan-todo.md` (state of one
conversation kept in its meta file), `api.md`.

## 1. What it is

The owner gives one conversation one objective. After each turn of that conversation ends, the daemon starts another one by itself, until
the model says the goal is done or blocked, a limit ends it, a turn fails, or the owner stops it. The owner does not have to write
"continue".

It is not a scheduled task (nothing is timed), not a workflow (one conversation, one model, no workers) and not the task file's `goal`
line (`agent-loop.md` E.3), which is a note the model keeps for itself.

## 2. Words

- **goal**: the objective and its state, kept with the conversation.
- **goal turn**: a turn the daemon started for the goal. Every other turn of the conversation is the owner's or a report's, as before.
- **driver**: the part of the daemon that starts goal turns.

## 3. The stored goal

A field `goal` of the conversation's meta file (`<id>.meta.json`), absent when there is none:

| Field | Meaning |
|---|---|
| `text` | the objective, the owner's words, 1 to 2000 characters, without characters that hide or reorder text |
| `state` | `active`, `paused`, `done` or `blocked` |
| `turns` | goal turns started so far |
| `maxTurns` | 1 to 50, default 10 |
| `reason` | why it is not `active`: a fixed word of the daemon (section 8), or with `done` and `blocked` the model's one line, at most 300 characters |
| `setAt`, `endedAt` | times |

One goal per conversation. A fork of a conversation does not carry the goal. Only a top conversation that began as a chat can have one:
not a voice call, a task's, a worker's, a subagent's, a mail watch's or a Telegram conversation.

## 4. Who sets it

1. **The owner only**, through the routes of section 10. No tool sets, changes or resumes a goal, so a model cannot give itself one and
   text from outside (a web page, a mail, a tool's output) cannot either.
2. The goal's text is the owner's message to the model, and it is shown to the model as such. It is not a system rule and gives the turn
   no right a turn of the owner's does not have.
3. Setting a goal while one is `active` or `paused` is refused (409): the owner removes the old one first (the window says so at a
   goal that stands at 50 turns, where Resume is off).
4. Setting a goal is the owner's word that the work goes on, as his Resume is: the mark of an earlier Stop of his in that conversation
   is taken off, so the new goal is not paused as `stopped` before its first turn.

## 5. The loop

The driver acts on one conversation when it is idle (no turn runs, nothing is queued) and its goal is `active`:

1. `turns` equal to `maxTurns`: the goal becomes `paused` with `turn limit`. Nothing starts.
2. Otherwise `turns` is raised by one **and saved before** the turn starts, so a daemon that dies and starts again and again still ends
   at the limit.
3. A goal turn starts, **only if the conversation is still idle**: the driver's text is never queued into a running turn. If the owner's
   own turn got there first, the count goes back by one and the driver waits for idle again.
4. When the turn ends, section 8 says what happens. After a turn that completed, the driver waits 2 seconds and begins at 1.

A turn of the owner's in a conversation with an active goal is a turn as always: attended, with cards. When it ends, the loop goes on.
The owner's words are in the history, so the next goal turn reads them.

## 6. A goal turn

1. Its input is one message written by the daemon: the fixed sentence "Continue working on the goal the owner set for this
   conversation." then the goal's text, then how to end (`goal_end`), then "turn N of M". The first goal turn has the same message.
2. It is sent as a task's turn is (`Via::Task`), so everything that holds for unattended work holds without new code: at a spend cap it
   **ends and raises no card** (`spend.md` section 4), the route reserve for unattended work applies, calls that only the owner may make
   are refused, paid media jobs cannot start.
3. **Every approval card of a goal turn is denied at once**, also a card of a subagent it started, with the fixed text "a goal turn runs
   without the owner: this needs his approval". This is enforced by the driver, whatever the model was told. What needs a card waits for
   the owner: the model can say so with `goal_end` and `blocked`.
   **A goal turn is judged by the rules of the permission mode `ask`, whatever the mode is**: in `trusted` and in `full` a call that
   would have asked the owner in `ask` raises its card there too, and the card is denied. So no mode lets a goal turn run what the
   owner would have been asked about. What `ask` allows without a card (a read, a remembered rule of the owner's, an override `allow`)
   runs as it does there; `read-only` stays `read-only`. Every reader of the mode that decides about a call asks the engine's
   `mode_for(session)`, also the rule of full control that runs a destructive call inside the project folder without a card
   (`full-control.md` section 2.1): it does not hold in a goal turn. (`permission/unattended.rs`.) One reader is left out and named
   here: the card of a root action says whether a spoken yes answers it (`root_card`), from the mode alone; a root action is
   refused in a goal turn before any card, so that card never goes up there. What goes with it:
   - **A conversation a goal turn started** (a subagent, a coding agent's run) is marked when it is made and stays judged as in `ask`
     to its end, also after the goal turn is over. A card it raises after the goal turn waits for the owner like any card. A child
     the owner's own turn started is judged by the mode, also while a goal turn runs, and **its card is not denied by the driver**:
     the driver denies only the cards of work nobody attends. The mark of a child is not taken off while the daemon runs (its
     conversation is not used again). A coding agent's run that a goal turn started is marked the same way, but the coding agent
     itself acts under its own profile (`coders.md`): the mark limits KAgent's calls in that conversation, not what the tool does
     inside its box.
   - **Every turn that is not the owner's own, after a goal turn ran in the conversation**, is judged as in `ask` too, until his
     next own turn there: the turn that the report of a child starts, the turn that a background command or a local media job
     wakes when it ends (nothing records who started those, so the conversation is marked), and a goal turn that failed and that
     the owner tries again (Retry goes on with the turn as it was; it does not make it his). Cards of such a turn wait for the
     owner. This also marks the report of a child the owner started himself when a goal turn ran since: the safe side. The owner's
     next own turn there is judged by the mode again.
   - **A Pause, a Remove or Stop all between the counting of a turn and its start** found no turn to cancel: the driver reads the
     goal again once the turn has started and cancels it when the goal is not the active one it started for.
   - **Work for later**: a call that starts or changes work that runs later without this turn (`tasks` add, update, run, resume; a
     skill written; a conversation moved) asks in a goal turn in every mode, so it is denied: a task has a conversation of its own
     that nothing marks.
   - **Whose mark it is.** The driver takes off only its own mark when the goal turn ended; a turn takes off its own when it ends.
     So a turn that a report started before the driver heard of the goal turn's end, or one that got there before a goal turn
     could start, keeps its mark.
   - **A restart.** That a goal turn ran since the owner's last own turn is kept in the conversation's stored meta
     (`afterUnattended`), because something outlives a restart: a local media job that ends and wakes a turn, a goal turn the
     restart cut that the owner tries again. Both are judged as in `ask`. It is also set by a turn that is unattended through a
     child alone (the owner's message came between the goal turn and the child's report), so what that turn leaves and its
     Retry are covered too. A fork carries it, and a fork whose copied
     messages end in a turn a task or a report started is marked whatever the original says now. The other marks are in memory only: after a restart no goal turn runs
     (section 9) and no child is alive. The field is in the meta that `GET /api/sessions/:id` returns (`api.md` section 21).
   - **Whose turn is the owner's own.** Only a turn that is sent as his own message (`TurnOpts::by_owner`: the window's message,
     Telegram, his voice) takes the conversation's mark off. A comment on a diff, a captured page and every other text that
     starts a turn are not, and are judged as in `ask` while the mark stands. Known: the live voice sends the text its own model
     wrote for `think` as the owner's message (`live/brain.rs`), so a spoken turn takes the mark off whoever's words they are.
   - **A root action** in any of this work is refused before any card ("a turn nobody attends"), also in a turn a report woke.
   - A turn tried again that was not the owner's own stays so when a message of his was steered into it and stands last.
   - Known and accepted: one own message of the owner takes the conversation's mark off while a background command or a media job
     of a goal turn still runs; its report then wakes a turn judged by the mode. Known: a plain Stop in the two seconds between
     two goal turns finds no turn, and the next goal turn starts (Pause and Stop all hold there).
4. It has the turn's usual limit of model requests. No other time limit.
5. Known and accepted: a message the owner sends while a goal turn runs is steered into that turn, which stays unattended to its end.

## 7. The model's one tool: `goal_end`

`goal_end {outcome: "done" | "blocked", reason}`: the goal is finished, or it cannot go on without the owner. `reason` is one line.

- It is carried out only in a conversation whose goal is `active`; anywhere else it is refused with one fixed sentence. Unknown keys and
  any other outcome are refused.
- It changes the goal's state and nothing else, so it needs no approval. It cannot set `active`, change the text or the limit.
- It is declared like any tool of the agent's own, also in a conversation without a goal: what counts is the refusal at execution.
- The turn it is called in runs to its end; no further goal turn starts.

## 8. How it ends or stops

| What happened | State | `reason` |
|---|---|---|
| the model called `goal_end` with `done` | `done` | the model's line |
| the model called `goal_end` with `blocked` | `blocked` | the model's line |
| `turns` reached `maxTurns` | `paused` | `turn limit` |
| a goal turn failed (a spend cap, the request limit, the provider, anything) | `paused` | `the turn failed` |
| a goal turn was cancelled, or the owner pressed Stop on any turn of the conversation, or Stop all | `paused` | `stopped` |
| the owner paused it | `paused` | `paused by the owner` |
| the owner removed it | no goal | |

A turn of the owner's own that ends cancelled without his Stop (the daemon's shutdown, say) does not pause the goal: the goal's next turn
starts when the conversation is idle. (This sentence was corrected to what is built and tested; the table once said "a turn of the
conversation was cancelled".) Stop all pauses every `active` goal, also one that waits for its first turn after a restart (section 9).

The reason of a failed turn is not copied: it is in the conversation's last turn, where the owner already reads it. `paused` goes on only
by the owner's Resume, which may raise `maxTurns`; `turns` is kept. `done` and `blocked` do not resume: the owner sets a new goal.

## 9. After a restart

The goal is in the meta file, so it is there after a restart. A turn that ran when the daemon stopped is marked failed, as always.
The driver starts after the daemon has bound its port (a second daemon that cannot bind starts nothing) and then:

- a goal that was `active` with a goal turn interrupted by the restart becomes `paused` with `the daemon was restarted`;
- a goal that was `active` between two turns goes on after 30 seconds.

## 10. API and events

All under the owner's guard, like the other routes of a conversation.

| Route | Does |
|---|---|
| `PUT /api/sessions/{id}/goal` `{text, maxTurns?}` | sets the goal and starts the loop; 409 when one is active or paused, 400 for a conversation that cannot have one |
| `POST /api/sessions/{id}/goal/pause` | `active` to `paused`; a running goal turn is cancelled |
| `POST /api/sessions/{id}/goal/resume` `{maxTurns?}` | `paused` to `active` |
| `DELETE /api/sessions/{id}/goal` | removes it; a running goal turn is cancelled |

The goal is part of the conversation's meta (`GET /api/sessions/{id}`). Every change emits `sessionMetaChanged`. From a paired phone the
goal can be read with the conversation, paused and removed; setting and resuming are refused there (`remote/class.rs`).

## 11. Money

A goal turn is paid for as any turn of the conversation and counts toward the same caps. There is no budget of the goal's own: the caps
of `spend.md` and `maxTurns` bound it. At a cap the turn fails, so the goal pauses (section 8) and the owner decides.

## 12. Security

- The loop only repeats what one message of the owner's could start, with fewer rights: no card is ever approved, and unattended rules apply.
- Nothing but the owner's route makes a goal `active`. A hostile page that a goal turn reads can make the model call `goal_end` (the work
  stops, the owner sees it) but cannot start, extend or rewrite a goal.
- The audit log has a `change` record for set, pause, resume, remove and each ending, with the conversation's id, the state and the
  count; never the goal's text.

## 13. Tests

No network, no key: a model of the tests' own. The loop ends at `maxTurns`; the count is saved before the turn; a failed and a cancelled
turn pause; `goal_end` ends with each outcome and is refused without an active goal; a card in a goal turn is denied; the driver's text is
never queued into a running turn; the owner's Stop and Stop all pause, and his Resume takes the mark of his Stop off; a conversation that
is not a chat is refused; after a restart an interrupted goal is paused and an idle one goes on; `goal_end` cannot set or resume a goal
(`crates/kagentd/src/goal/tests.rs`). Also tested: a new goal after the owner's Stop runs its turns; Stop all in the wait after a restart; the audit records of pause, resume
and remove, without the goal's text; a fork has no goal. Unattended work (`goal/tests_unattended.rs`,
`crates/kagent-core/src/permission/tests.rs` and `tests_unattended.rs`, `crates/kagent-core/tests/subagents/unattended.rs` with a real subagent): in `full` and
`trusted` a call that `ask` would ask about is denied; a destructive call inside the project folder is not run unasked; work for later
is denied; a child of such a turn asks after the turn, and so does the turn its report starts; a child the owner started is judged by
the mode; a turn that ends after the owner's Resume does not pause the goal again; a call only the owner may confirm and one that
runs only where he is (as a paid media job) are refused before any card, in `full` and `ask`; at the spend line where the owner
would be asked the turn ends with no card and no request, and the goal is paused; the turn that a background command of a goal turn
wakes asks in `full` (`crates/kagent-core/tests/background.rs`, a real command); a turn started for a goal paused meanwhile is
cancelled (the function; that the driver calls it right after the start is read from the code by a test); a card of the owner's own
turn is not denied by the driver; the driver takes off only its own mark; after a restart the turn a report wakes is unattended
(the stored mark); a turn marked through a child alone marks the conversation again; a root action in a goal turn raises no
card; a turn tried again, and any text nobody marked as the owner's message, is not his; a fork is marked by
the turn it ends in. Not tested: that `set` and `resume` take their change back
when the Stop mark cannot be cleared (no store that fails is at hand); the `widens` flag of the real `tasks` tool is tested in
`remote/tests_tools.rs`, not through a goal turn; a local media job as what wakes the turn (the same path as a background command); the request limit as the cause of a
failed goal turn (any failed turn pauses), the route reserve, a real paid media job (the refusal is tested on a tool of its kind), a
coding agent's run started by a goal turn (marked at the same place as a subagent, `children/coder.rs`).

## 14. Parts

- **G1** (built): the stored goal and `goal_end` (`kagent-core/src/goal.rs`, `agent/goal.rs`), the driver and the owner's acts
  (`kagentd/src/goal/mod.rs`), the routes (`goal/http.rs`), the audit records, the restart (after the port is bound, `server.rs`).
- **G2** (built): the window. `/goal <text>` in the composer sets the goal and is never a message (`web/src/goalCommand.ts`); the strip
  above the composer shows the text, the state, the reason and the count from the conversation's meta, with Pause, Resume (not at the
  limit) and Remove (`web/src/components/GoalStrip.tsx`). The limit of turns: `/goal --turns N <text>` sets it with the goal, and at
  the limit the strip's button resumes with ten more (never above 50; at 50 Resume is off). Suite: `scripts/test-goal-web.py`. Not tested: the window against the real daemon and a real model.

## 15. Open

- A goal whose model never calls `goal_end` and does nothing useful runs to `maxTurns`; there is no check for "no progress".
- A goal turn's message counts as the owner's words for the task file's "latest request" (`agent-loop.md` E.3).
- No goal in a Telegram or voice conversation, and none set from a phone.
- With the tool mode `core` (`agent-loop.md` D.1) `goal_end` is not among the tools declared in every request: the model finds it with
  `tool_search`, and the goal turn's message names it.
- A subagent that a goal turn started and that still runs when the turn has ended raises its cards to the owner; only cards raised
  while the goal turn runs are denied; after it they wait for the owner, and the child stays judged as in `ask` (rule 3).
- An act of the owner on the goal (set, pause, resume, remove) while a goal turn unwinds: the end of that turn (cancelled, failed) is
  not put on the goal that is there then. A goal that cannot start because the mark of his Stop cannot be cleared is taken back
  (set) or paused again (resume), never left active and undriven.
- As built, `reason` of a failed turn is the fixed `the turn failed` also when the turn could not start at all.
- The owner's Resume takes off the mark his Stop left on the conversation (`agent-loop.md`, the pause): without that a goal turn after
  a Stop would answer in words only.
