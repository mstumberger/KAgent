# Side question (v0.0.4)

The owner asks something about the open conversation while its turn runs ("which file was that?", "why not sqlite?") and gets an answer
beside the chat. The question and its answer never enter the conversation, and the turn goes on. Status: Q1 and Q2 are built.

Stages, one pull request each: **Q1** the daemon: the request, the route, the events. **Q2** the chat window: `/btw` and the panel.

## 1. What the owner sees

- `/btw <question>` in the composer, while a turn runs or not. `/btw` alone opens the panel with an empty box. The name joins the built-in
  commands (`web/src/commands.ts`); a skill of that name is reached no more by `/btw`.
- A panel above the composer: the question, the answer as it is written, the model's name, and what it cost or "free" on a local model.
  Buttons: **Stop** while it writes, then **Copy**, **Ask in the conversation** (the question goes into the composer, not sent) and **Close**.
- One line under the answer: "Not part of the conversation. KAgent's work does not know about it."
- One side question per conversation at a time. A new one replaces the finished one; while one is answered the next stays in the composer. Closing the panel, a reload or a restart loses it: nothing is
  stored.
- Each question stands alone: the model does not see the side question before it.
- To correct the running work the owner writes a normal message: it is given to the turn at its next request. The panel does not do that.

## 2. The request

It is built from what the conversation's own request holds, so that a provider's prompt cache is read and not paid for again (`context.md`
section 6), with one user message after it.

| Part | What is sent |
|---|---|
| model | the concrete model the conversation asked last (`SessionState.asked`), when the choice of model did not change since; else the chosen one, a route's first usable entry (`Routes::peek`, which records nothing) |
| `system`, tools, `layout.system_static` | those of the last request, which the loop keeps in memory per session (new); after a restart built as the context view does (`context_usage`) |
| history | the stored messages now, through `next_history`: the summary there is, old payloads shortened where that is allowed |
| images, recalled memories, marks | the same steps as in a turn: `images_for_request`, `recall_rule`, `marked` |
| the last message | the frame below with the question |
| options | those of the conversation, unchanged: a lower output limit would cut off a model that thinks first, and another reasoning level loses the cache |

The frame, in the user role: "[side question] The owner asks this beside the conversation. Answer it from what is above, briefly, in the owner's
language. Do not go on with the work and call no tool. If the answer is not above, say so." and then the question.

- **The tools are declared and never run.** Leaving them out would change the start of the request: the cache is lost, and Anthropic's models lose
  their earlier reasoning (`context.md` section 6.6). A tool call in the answer is dropped in code. An answer with a call and no text shows: "The model wanted to
  use <tool> to answer. Ask it in the conversation." There is no second request.
- **A call that runs now** has no result yet, and `sanitize_history` would say "no result recorded (interrupted)", which is false. For a side question the
  result reads "still running". The text the turn is writing at this moment is not in the history, and the model is not told of it.
- **Too large**: when the request and 2,048 tokens for the answer do not fit the window, nothing is sent: "The conversation is too long for a side question.
  /compact makes room." A side question never summarizes and never trims.

## 3. What it must not touch

The turn may run at the same moment, so the side question only reads the session. It must not:

- store a message, change the meta, the title, the todo list, the task file, the recording or `lastTurn`;
- call `previous_end`, which remembers the end of the last request: a side question there would misplace the turn's next cache marker. It passes the known
  value, read without writing;
- call `Routes::walk`, which writes the turn's record and drops the limit a workflow waits to read;
- call `keep_declared`, `context_answered`, `keep_task`, `push_notes`, `take_queued`, or write `asked`, `last_input_tokens` or `context`;
- send `turnStarted`, `textDelta`, `turnFinished` or `contextUsage`: the voice pipeline and the windows take those for the turn's own;
- hold a lock of the session while the model answers.

Two things may be written: an image's description that is made for the first time (stored as in a turn), and the counters of section 5.

**What it cannot promise.** A local model usually answers one request at a time (`parallel = 1`, `local-models.md`): the side question waits for the
turn's request, and the turn's next one may wait for it. The panel then says "Waiting: this model answers one question at a time." At a cloud provider both
count toward the same rate limit. When the conversation's model was changed to another local model, asking may load it and push the running one
out of memory: refused while a turn runs, with "The running turn uses another local model."

## 4. API

- `POST /api/sessions/:id/side {question, accept?}`: `202 {sideId, model, waits}`; `waits`: a local model whose turn runs now. `question` is 1 to 4,000 characters. 404 unknown session; 409 for a
  side question that runs already, a subagent's, a run's or a coder's session, an empty conversation, a request that is too large (section 2) or one the
  spend guard stops (section 5).
- `DELETE /api/sessions/:id/side/:sideId`: stops it. 404 when it is over.
- `POST /api/sessions/:id/side/decline` (no body): the owner's no to the price of section 5. 204; 404 when no price of this conversation waits for an
  answer.
- Event `sideAnswer {sessionId, sideId, state, text, error?, cost?}`, `state` one of `writing`, `done`, `stopped`, `failed`. `text` is the whole answer so
  far, sent at most every 100 ms, so a window that missed one is right again at the next. Every open window receives the event; the panel
  opens only in the window that asked, which knows the `sideId`.
- The answer goes through the daemon's redactor before it is sent; while it is written its last unfinished word is held back, since half a key is not
  recognized as one. The conversation's note mark (`agent-loop.md` I.6) is taken out as well.
- A side question fails when no answer has begun after 300 s (a local model may first finish the turn's request). It ends at a stop of the daemon and at
  **Stop all**. **Stop** of the turn does not stop it, nor the other
  way round. Deleting the conversation stops it.
- No retry on another model: a failure is shown with its reason. The provider layer's own retries before the first byte stay.
- A phone (`remote/routes.txt`): the three routes pass, like `/messages`.

## 5. Money and the rules of a project

- **The project's provider rule** holds: the request is made inside `CALL_PROJECT` with the folder read now, so the provider layer refuses it as it
  refuses a turn (`routes.md` section 12.5). Its row joins the table there. The route has answered 202 by then: the panel gets the reason as
  the failure of the answer (`state: failed`), and the provider gets no connection.
- **The caps** of the spend guard hold (`spend.md` section 3, rule 1): a request that would pass one is not sent, and the panel says which.
- **What is counted**: an answer that ended is counted against the caps with what the provider reported. An answer that was stopped or
  that failed is **not counted**, because the provider reports no use for a request that was cut off. A turn of the conversation has the same
  rule (`agent/mod.rs`: the cost is recorded after the answer). Known and accepted by the owner (2027-01-02): what a provider charged for
  the part it had written before the Stop is in no cap.
- **The ask line** (rule 2): no approval card, because its "Summarize first" would change the conversation and a waiting card would stand among the
  turn's. Instead the route answers 409 `cost` with `{estimateMicro, currency, tokens}`; the panel shows "This question costs about X" with
  **Ask** and **Cancel**, and **Ask** sends `accept: <estimateMicro>`. The daemon counts again and sends only when the new estimate is at most
  1.2 x `accept`. The answer to that question is in the audit log like the card's, the no as well as the yes: an `approval` record with
  `{tool: "spend", summary: "Side question", model, tokens, estimateMicro, currency, decision}`, `decision` being `allowOnce` or `deny`, and the
  device when a phone answered. **Cancel**, closing the panel while the price stands, and whatever else takes a shown price off the panel without a yes (the empty box opened
  anew, another question in its place) send `POST .../side/decline`; before another question it is sent first and waited for, so the no is
  not taken for a no to the new one's price. The record of a no holds the
  figures the daemon answered with, which it keeps in memory per conversation until the yes, the no, the next side question of that conversation that reaches the cost check (whatever comes of it there: a newer
  price, a model without a price, a cap that stops it; a question refused before that check, as in an empty conversation or one
  that is too long, leaves the price standing) or the end of the conversation: the
  window sends none. A window that is closed or reloaded on the price leaves no record: nothing was answered. No yes is remembered for a later question.
- The owner is there by definition: the route is the window's. No tool, task, bot or workflow can ask a side question.
- What it used is counted like every request (`usage.sqlite`, source `chat`) and against the conversation's day (`Spend::answered`). It does not
  join the totals of the context view, which describe the conversation's own requests.

## 6. Code

- `kagent-core/src/agent/side.rs`: the request, the frame, the running side questions by session, the answer. `Agent::side_request` is a pure read
  of the session. `agent/mod.rs` gains one line that keeps the last request's fixed part; `context_view.rs`
  gives what the next request would have (`next_fixed`), for the context view and for this.
- `kagentd/src/side_api.rs`: the routes. `protocol/event.rs`: `SideAnswer`.
- `web/src/components/side/`: the panel (`SidePanel.tsx`) and its state per conversation (`side.ts`). `web/src/commands.ts`: the command, which
  `Chat.tsx` takes before an edit, the Plan toggle and the attachments: they stay as they are.

## 7. Tests (no root, no network, a scripted model)

- The stored messages, the meta file, `asked`, the cache's end, the declared tools and the context view are byte for byte the same before and after a side
  question, with and without a running turn.
- The request is the turn's last request up to its last message (the check of `cache_prefix.rs`), then the frame; the turn's next request is still a
  continuation of its own last one.
- A turn that waits in a tool call goes on and ends as without the side question; the call reads "still running" in the side request only.
- A tool call in the answer runs nothing; with no text the sentence of section 2 comes.
- Too large, a cap, the ask line with a fitting and a too small `accept`, a project's rule (against fake providers: the refused one gets no
  connection), a second one at the same time, the session of a subagent, of a run and of a coding agent: refused, and the model was not called.
- `waits`: false with no turn, true for a local model whose turn runs, false for a provider's model beside it; another local model is refused.
- The owner's answer to the price: Cancel writes one `deny` record with the daemon's figures, Ask one `allowOnce`; with no price there is nothing
  to decline, and a deleted conversation takes its price with it.
- An answer that has not begun after 300 s fails at 300 s (a paused clock); one that began is waited for.
- Stop, a deleted conversation, a failing provider: one last event with the right state.
- No event of a turn is sent. The voice pipeline says nothing.
- The answer holds neither a stored key nor the mark: not while it is written, not when it is done, not in the reason of a failure.
- The window (`scripts/test-side-web.py`): `/btw` during a turn sends no message, the panel in each state, the price, Stop, a small window, both themes.

## 8. Not built, not verified

- Not built: follow-up questions, a side question by voice or Telegram, one that may read files, keeping an answer.
- Not verified: how much of the cache a real provider reads for the side request, and what a llama.cpp router with one slot keeps of the turn's prompt
  after it. Both are to be measured in Q1, the second on a local model.
- The branches `context/detail-view` and `context/c0-colours` are not on GitHub, so whether they change the chat window at the same place was not
  checked. Here it is one line above `UsageLine` in `Chat.tsx` and one block in its `onSubmit`.
