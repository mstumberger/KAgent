# Spec: what a model request carries, the context usage view, and keeping it clean

Status: v0.0.3, 2026-12-07. Why: the session "I want a vst plugin for windows" (`ee98b489`, about 1,090 messages, DeepSeek over its
anthropic endpoint) sent requests of 240 to 270 thousand tokens before its first compaction, which only a 429 ("500,000 input tokens
per minute") caused. After that summary 720 KB were still sent with every request: replayed reasoning 38 %, file contents written
through `shell` heredocs 26 %, twenty copies of the task note, and 17 `agent_wait` answers that each repeated a 40 KB report. Its
subagents were stopped at 25 requests with half a sentence as their report, ran on the global chat model instead of the
conversation's, and the parent never saw how much of its window was used. This spec covers the view of the context (sections 1 to
3), what keeps it clean (section 4) and what keeps the orchestration in step (section 5). Related: `compaction.md`, `agent-loop.md`
sections C to F, `agents.md`, `usage.md` section 2.

## 1. The parts of a request

A model request is the system text, the declared tools and the history (`agent/mod.rs`, `turn_loop`). The view splits it into
parts, counted in characters on the request as it is sent (after compaction, trimming, the shortening of section 4.3 and the
images of `vision.md`):

| id | Label | What |
|---|---|---|
| `system` | System prompt | the system text: the prompt, the folder's block and its `AGENTS.md`, skill blocks, the plan blocks |
| `tools` | Tools | the declared tools: name, description, input schema (`context::spec_chars`) |
| `summary` | Summary | the synthetic summary message of a compacted conversation |
| `messages` | Messages | the owner's messages and the assistant's text (an image counts as `context::image_chars`) |
| `toolIo` | Tool calls and results | the inputs of the assistant's tool calls and the tool results |
| `reasoning` | Reasoning | replayed reasoning of earlier answers (`provider_state`: thinking blocks; `reasoning`: what a local model thought, kept only for a server that wants it back, `local-models.md` section 13E.3) |
| `notes` | Notes and reports | notes of the daemon (`via: note`), reports of subagents and background tasks (`via: agent`), the screen watch |

A part with no characters is left out. `context::message_chars` counts `provider_state` too (it did not: trimming and the
compaction trigger missed about a third of the session above).

## 2. The view

```
ContextUsage {sessionId, model, window, compactAt, used, measured, parts: [{id, label, chars, tokens}],
              tools, messages, last: {input, cached, output, reasoning} | null, cost: {micro, currency, estimated} | null,
              total: {requests, input, cached, output, reasoning, costUsd, spent?, unpriced?}, at}
```

- `window`: the context window of the model the request went to (`AgentConfig::context_tokens`); 0 is unknown.
- `compactAt`: the tokens at which the soft line of compaction summarizes: `min(window, compaction.maxContextTokens) *
  thresholdPct / 100` when compaction is on and a summary can be made (`compaction.md` section 1); 0 when it never does. For a
  model with a price `compaction.maxContextTokensPaid` stands in for `maxContextTokens` (the paid line).
- `used`: the provider's count of the request's prompt (`Usage.inputTokens`, the cached part included, section 4.1) with
  `measured: true`; before the answer, or from a provider that reports none, the estimate `ceil(chars / 3)` with `measured: false`.
- `parts[].tokens`: `used` split by the parts' share of the characters (the provider's count sets the total, the characters only
  split it, as ZCode does); the rounding error goes to the largest part, so the parts add up to `used`.
- `tools`, `messages`: how many tools were declared and how many messages the request carried.
- `last`: the answer to that request: prompt tokens, the cached part, output tokens, the reasoning part.
- `total`: the conversation's sums over every model request of its turns (`SessionMeta.tokens`, saved with the meta at the end of
  each turn, so a restart keeps them); `costUsd` is the sum of the costs the answers reported, `null` when none did (`usage.md`
  section 9: never an estimate). A subagent's requests are in its own session.
- `cost` (since 2026-12-12, `spend.md` section 2.4): what the request cost, reported or estimated from the model's price; `micro` null is
  unknown (no price), never 0. `total.spent` is the conversation's costs by currency in micro-units and `total.unpriced` the requests
  with an unknown cost. The spend guard holds each request against the owner's caps before it is sent (`spend.md` section 3).

When: built for every model request of a turn from the request itself, completed with the answer's usage and sent as the event
`contextUsage {sessionId, usage}` (`api.md` section 7). The daemon keeps the last one per session in memory; a compaction drops it
(the next request is another one). A summary request, a title and the live voice model never change it.

`GET /api/sessions/:id/context` (`api.md` section 6): the kept view, or when there is none (a restart, a compaction, a session that
never ran) an estimate of the next request: the system text of the session's model and folder (`Agent::config` with no user message:
memory recall is not run for it), the tools a request would declare for the latest owner message, the stored history as the next
request would carry it (summary, section 4.3), `measured: false`, `last: null`, `total` from the meta. 404 for an unknown session.

## 3. The ring and the card (web)

`components/ContextRing.tsx` in the composer's bar, before the attach buttons; not in the widget. A 16 px ring filled with
`used / window` (no fill and no percentage with an unknown window), in the accent colour, amber (`--signal`) from `compactAt`, red
(`--bad`) from 95 % of the window. Its label: "Context: 41 % of 200K". Hover or a click opens the card above it (a click pins it,
Escape or a click outside closes it), as the limits ring does (`usage.md` section 7):

```
Plan       Requests per day 47 / 50          (the tightest limit of the answering provider; "No limit known")
Session    $0.42 reported                    ("12 requests" when no answer reported a cost)
Cost       ≈ 0.56 USD this request · ≈ 3.10 USD conversation   ("unknown: no price"; "free" for a local model; spend.md section 6)
Tokens     ↑ 84.9K (84.9K cached)  ↓ 1.0K (581 reasoning)      (the conversation's totals; a bracket only when not 0)
Context
[ segmented bar, 8 px: one segment per part; its width the part's share of the window, or of what is used ]
(of the window) (of what is used)     (two-way switch; only with a known window)
41 %                                    200K
> ■ System prompt                25.6K   13 %
v ■ Tools (17)                   55.3K   28 %
      > files (6)                12.0K    6 %
        and 3 more, 1.2K tokens
  ■ Messages                      1.6K   <1 %
...
Free                                     118K       (window - used; not shown with an unknown window)
Before it compacts                        78K       (compactAt - used, when compactAt > used)
Sizes of items are estimates by characters.        (once, when any part has a group)
> Not sent now                                      (collapsed; only when there is something in it)
Compacts at 160K                       (when compactAt > 0)
Estimated: no answer measured yet      (when measured is false)
Compact conversation                   (POST /api/sessions/:id/compact, then the view is read again)
View usage...                          (Settings -> Usage)
```

- The card is 380 px wide (`max-width: calc(100vw - 24px)`) and stays inside the chat column: in a narrow window it is moved
  to the right and made narrower. It is at most 70 % of the window's height: the list scrolls inside it, the rows above the list and the two actions stay.
  A click inside the card pins it, so a card that shrinks under the pointer does not close.
- A row is a square colour dot, the name, the tokens (right-aligned) and the percentage. A part with a group has a chevron and
  opens in place (a button with `aria-expanded`); an item with `children` opens one level more; what is not listed (`more`) is the
  last, dim row ("and 212 more, 18.4K tokens"). `count` stands after the name ("Assistant (41)"), `note` is dim text after it. An item's
  percentage is of the window like its part's (of `used` with an unknown window).
- "Not sent now" says what exists but was not sent, with no share of the bar: "Tools not declared" (per group: name, count, size),
  "Skills listed by name only" (the names), "Old results shortened" (how many, characters left out).
- A row of a stored message (`index`) is a button: it closes the card, scrolls the conversation to that message and marks it for
  about two seconds. Its start stands 24 px under the top of the list, so the mark is seen whole. Only a row that opens
  (`aria-expanded`) has a chevron.
- Tool groups are shown by their display names (`web/src/settings/groups.ts`, the one source; an MCP server as "MCP: <server>"),
  under Tools and under "Not sent now".
- Reading: the card reads `GET /api/sessions/:id/context?detail=1` when it opens, again on a `contextUsage` event of the open
  conversation while it is open, and after a compaction. The ring and the store keep using the plain view (the event carries no
  detail). Open rows stay open across a re-read (by part and item id). An answer without `groups` and `notSent` (an older daemon)
  draws the card without chevrons and without "Not sent now", never an error. The fields of the detail are section 8.
- Leaving out (section 10). A row whose item carries `leave` has a small button "Leave out", shown on hover and on keyboard focus,
  always on a touch screen. The click sends nothing: the row becomes the confirm, which names the row: `Leave "Files" out of this
  conversation?` (in "Left out by you": `Put "Files" back into this conversation?`), then "The next request is sent without the
  prompt cache (about 41.2K tokens as new input)." with "Leave out" and "Cancel" (the number is the view's
  `used`). The confirm sends `PUT /api/sessions/:id/context/off` with the whole new list, read with `GET` just before; the card
  then reads the view and the detail again and shows "Applies to the next request" until a `contextUsage` event of the
  conversation arrives. "Not sent now" has the block "Left out by you" (`notSent.leftOut`) with "Put back" per entry (the same
  confirm and `PUT`), and "3 left out of this conversation" stands above the list while anything is left out. While a turn runs
  the buttons are disabled with the title "Wait for the turn to end". A refusal (400, 409, a paired phone without a Step-up) is
  shown in the card with the daemon's words. No other button and no keyboard shortcut leaves anything out; only the owner's press
  on the confirm sends.
- The bar's widths are each part's tokens over the window, or over `used` (the bar is then full). Under 15 % of the window the
  switch starts on "of what is used" (on a large window the share of the window is a sliver that reads as a grey line), from
  15 % on "of the window". The owner's click holds while the card is open. With an unknown window the bar is the share of
  `used` and there is no switch. The percentages of the legend do not change with it.
- A part's percentage is its tokens over the window (Copilot's way: the legend adds up to the total), rounded; above 0 and under 1
  it is "<1 %". With an unknown window the percentages are of `used`.
- Numbers: under 1,000 as they are; under 100,000 with one decimal and K ("84.9K", "1.0K"); under a million whole K ("200K"); then M
  with one decimal unless whole ("1M", "1.2M").
- Colours per part from the theme (dark and light): system blue, tools violet, summary teal, messages green, tool calls and results
  amber, reasoning pink, notes grey.
- The window reads the view when a conversation opens and when the card opens, and takes `contextUsage` events of the open one.
  "Compact conversation" is disabled while a turn runs and while it works; an error is shown in the card.

## 4. Keeping the context clean

### 4.1 Prompt tokens with their cached part

`Usage` (`protocol.rs`) gains `cacheReadTokens` and `reasoningTokens` (0 when not reported, left out of JSON then). `inputTokens`
is the whole prompt:

- anthropic-messages: `input_tokens + cache_read_input_tokens + cache_creation_input_tokens` (that API counts the cached part
  apart; DeepSeek's anthropic endpoint does the same and puts the whole usage in the last `message_delta`, which wins over
  `message_start` for every field it has). `cacheReadTokens` is `cache_read_input_tokens`.
- OpenAI style: `prompt_tokens` as before; `prompt_tokens_details.cached_tokens` (DeepSeek: `prompt_cache_hit_tokens`);
  `completion_tokens_details.reasoning_tokens`.
- Responses API: `input_tokens_details.cached_tokens`, `output_tokens_details.reasoning_tokens`.
- Gemini: `cachedContentTokenCount`; `thoughtsTokenCount` (already in `outputTokens`) as `reasoningTokens`.

So `last_input_tokens` (the compaction trigger, `compaction.md` section 6) is the real prompt: with DeepSeek it was the uncached
remainder, often under 300 tokens for a prompt of 150,000. The usage counters count cached prompts as input from now on.

### 4.2 Compaction on a large window

`compaction.maxContextTokens` (`config.md` section 11): the soft line works on `min(window, maxContextTokens)`; default 200,000, 0
switches the cap off, else 32,768 to 4,000,000. With the defaults a model with a window of a million tokens is summarized at 160,000
and back to 120,000, instead of at 800,000. The hard line (trimming to the real window) is unchanged. The summary request may answer
4,000 tokens (was 1,500, and the 1,200 words it asks for were cut mid-sentence; a reasoning model spends part of it thinking).

### 4.3 Old tool payloads are shortened in the request

The stored session is never changed; only what a request carries. In the history of a request (the summary message not counted),
the messages before the last 30 are old; the line moves in steps of 10 messages, so the start of the request stays the same for
several requests and a provider's prompt cache keeps working. In an old message:

- a tool result over 2,000 characters keeps its first 600 and ends with
  `[... 14522 more characters of this old result are left out: run the tool again if you need them]`;
- a string in the input of an assistant's tool call over 2,000 characters (a heredoc, the content of `write_file`) keeps its first
  600 and ends with `[... 9120 more characters left out]`.

Never shortened: the owner's messages, notes and reports, the assistant's text, reasoning, images, a result of an error.
Not at all for a model of Anthropic's API that runs the history-editing check (section 6.6): there every old payload goes whole.

### 4.4 The hint of the declared tools is the owner's

`core` declaring (`agent-loop.md` D.1) hints groups from the latest **owner** message: text, voice, Telegram or a task's prompt. A
report of a subagent or a background task (`via: agent`) is not one: "[Task bg_... finished]" declared the `tasks` group in 253 of
471 requests and "Open questions:" the 22 tools of `desktop` in 139, and the tool set changed 20 times in 222 requests, which
breaks a provider's prompt cache. A session with no owner message (a subagent) takes its latest user message, its job.

### 4.5 The task note (`agent-loop.md` E)

- The file's sections: Goal, Latest request, In progress, Left, Decisions and notes, Files touched (newest first), Done (the oldest
  steps give way first). The note is rendered for its own size (3,000 characters) the same way, never cut from the end of the file
  (that cut "Left" and the notes).
- A path is not a secret: `secrets::scrub` and `find_secret` check a word that starts with `/`, `~/` or `./` one path segment at a
  time (a segment of 32 or more key-like characters is still removed). Every file of the session above was `[removed]`.
- A note whose first 60 characters (case and spaces ignored) are those of a note already kept replaces it.
- It is given when it is due (a compaction ran, or a turn began) **and** no copy of it is in the stored messages the next request
  carries (those after the summary). The session above carried 13 copies after its summary.

### 4.6 A report is given once

A child's end is **delivered** once its parent got it: the notification was stored in the parent's session, or `agent_wait` or
`agent_run` (`background: false`) answered it. `agent_wait` with no ids waits only for the children whose end was not delivered and
lists the others in one line each: `[Agent "<title>" done in 12 s] reported earlier (agent_wait with its id repeats it)`. With ids it
answers as before.

### 4.7 A big result is saved to a file (v0.0.3, 2026-12-12)

A tool result over 8,000 bytes (`BIG_RESULT`; a tool whose own `max_output_bytes` is smaller keeps its limit and the old cut) is not
kept whole in the history. After the redaction of secrets, exactly as for every result (`token-guard.md`), the whole text is written
to `<data>/task-out/<session id>/<call id>.txt` (the file 0600, the session's folder 0700; names are cut to letters, digits, `-`, `_`, so a call id from the provider can hold
no `/` and no `..`). The session's folder and the file are opened without following a link; the file is cut and written only
when it is a regular file with one name, so a link or a hard link planted at that name is never written through.
The model gets this, in the stored message too (the history is append-only, so the prefix does not change, section 6):

```
<the first 2000 bytes>
[... 31340 bytes left out ...]
<the last 500 bytes>
The whole output (33840 bytes) is saved: read_file /home/.../task-out/<session>/<call>.txt (use start_line and max_lines).
```

The cuts are on character boundaries; the bytes of the gap are the whole minus the head and the tail. A file that cannot be written
falls back to the old head-and-tail cut. Left whole: a tool whose contract says `keep_whole` (`load_skill`, `tool_search`: the model
needs their text as it is; no other tool declares it today), and `read_file` itself (a read is already a pointer to its file and takes a
range; the saved file is read in ranges and a result of it is never saved again).

`read_file` may read this folder for the session that owns it and for its subagents at any depth, and for no other session
(refused with `... the saved output of another conversation`; dots and links in the path are resolved first). Nothing else of the data
folder is opened by this: the credential rule of `read_file` (`token-guard.md`) still applies to every path, a file directly in
`task-out` (a background task's log) is as readable as before, and the other files of the data folder keep the rules they had. The
files of a session go when it is deleted (`DELETE /api/sessions/:id` removes the folders of its subagents too). The footprint sweep
(`footprint.md`, `taskOutDays`) looks at the files directly in `task-out` only (depth 0), so the session folders stay until their
session is deleted: a pointer in a live conversation never goes stale (open: a folder left by a crash is not swept).

Switch: `compaction.bigResultsToFile` (default on). Off: the old head-and-tail cut at the tool's limit.

### 4.8 A re-read of an unchanged range answers "unchanged"

The loop remembers per session, for each `read_file` that succeeded, the canonical path, `start_line` and `max_lines` (with the defaults
filled in), the size and the modification time of the file before the read, the call and the length of its stored result. A
`read_file` of the same path and range answers

`Unchanged since your read at message N (same range). The content is above.`

when the file's size and mtime are the same, and the result of that earlier read is still in the request in full: it is in the history
the next request would carry (after the summary) and the shortening of section 4.3 has not cut it. N is the number (from 1) of that
result among the stored messages. A file that changed, another range, a result that was shortened, and a read before the last
compaction are read normally; the new read is the one the next re-read refers to. The record is cleared at a compaction and when the
session ends. An error is never recorded. Nothing is stored for the "unchanged" answer itself, so the earlier read stays the record.

Switch: `compaction.unchangedReads` (default on).

### 4.9 The third identical read-only call is not run

When a call whose assessment is `read_only` has the same tool and the same arguments as two earlier successful calls of the same turn,
and those two returned the same output, the third does not run. Its result is

`Not run again: this exact call returned the same answer twice in this turn (messages N and M). Use that answer, or change the arguments.`

Not applied: to a call that is not read-only; to `read_file` (section 4.8 is its rule, and a file may change between two reads); to
the polling tools `task_output`, `agent_wait`, `agent_list` (the answer is expected to change); to a call whose two earlier outputs
differed (polling something that changes is legitimate); to a call of another turn; and a call that is not read-only, run in between,
ends the record (the same question may have another answer after a change). A call that is refused or fails is not counted. The note is
decided after the hooks and before the permission card, so no card is raised for a call that does not run. Where the two earlier results
are not yet stored (calls of one parallel batch) the call runs.

Switch: `compaction.repeatNote` (default on).

### 4.10 The session's mark and the flag line (`agent-loop.md` I.6; security review 2 of #309)

What is stored and what is sent differ in two ways, both made at the last step before the request goes out, after the recording and
the context view (so neither holds the mark): every real daemon note is sent with this session's mark in its first line, and a
`user` or `tool` message that imitates a note's words is sent with one flag line in front of it. The stored messages, the session
file and the task file never hold the mark; the system text's block 2 begins with the sentence that names it (the static prompt before it is the same for every conversation). A daemon restart makes a
new mark, so block 2 and the notes of the history change once (one cache miss after a restart).

## 5. The orchestration

- **The budget is the limit.** `agent_run`'s `budget_calls` sets the child's request limit to `budget_calls + 1` (the last request
  writes the answer), within 1 to 80; without it the profile's `maxIterations`. The subagent block says the limit: "You can make at
  most N model requests for this job: write your final answer before you run out." (A budget of 150 was written into the brief
  while the child stopped at 25.)
- **The last request answers.** At the limit of any turn (`maxIterations`: the chat's, a profile's, a job's) the loop stores a note,
  "You reached the limit of N model requests for this turn. Make no more tool calls: answer now with what is done and how it was
  checked, what is not done, and what should happen next.", and makes one more request with no tools. Its answer is stored (any
  tool call in it is dropped); the turn then ends failed with "stopped after N model requests (max iterations)". A subagent's report
  is that answer, with the error. Before, the parent got the last half-sentence ("Now creating the KickEngine...") and the owner of a
  chat turn got no answer at all.
- **The model is told what is left** (2026-12-18, #297). A turn whose limit is 8 or more gets one note before the request after
  three quarters of the limit were used (request 31 of 40): "You have used U of the N model requests of this turn: L more with tools,
  counting this one, then one last answer without tools. If the work will not be finished in them, stop looking further: finish the
  step you are on, then answer with what you found, what is not done and what is needed next." (U = N * 3 / 4, L = N - U: requests
  U+1 to N have tools, request N+1 is the answer; 40: 30 and 10; 9: 6 and 3; 8: 6 and 2.) It is a stored note (`via: note`),
  once a turn. Before, a chat turn learned its limit only at the limit: a weak model spent 40 requests searching the same few
  names and was stopped mid-search.
- **An empty answer at the limit is asked again once, with why.** The last request's answer has no text (a tool call in it was
  dropped, or nothing): the loop stores a second note, "That answer had no text (tool calls are off for this request; the call in
  it was not run). Write the answer in words now." (the part in brackets only when a call was dropped), and asks once more. This
  retry is the limit's own: an empty answer earlier in the turn does not use it up. A second empty answer is not the end of the
  turn with "the model gave no answer": the account below is the answer.
- **The daemon's account ends a turn at the limit.** After the last request the daemon adds its own account to the model's answer,
  after a blank line, in the same stored message (a subagent's report is its last answer, so it holds both), or stores it as the
  answer when the model gave none; it is streamed like an answer, so the owner never sees only an error. It does not
  depend on the model obeying the note (the session of #297: the model answered the note with "Let me continue ... let me check").
  Its text, from what the loop counted in this turn (tool names, counts and failures; never a tool's output, which is untrusted
  data and must not become the assistant's words) and the conversation's open todo items:

      Stopped at the limit of 40 model requests of this turn, before the work was finished (this account is KAgent's, not the model's).
      - Ran: shell 35 times (2 failed, 1 refused), terminal 2 times (1 failed), todo_write once.
      - Still open: <item>; <item> (at most 5, then "and N more").
      - The model gave no answer at the limit.          (only when both answers were empty)
      What was done is kept: a new message goes on from here; a narrower request or another model may finish sooner.

  A call refused by a rule, a permission, a project's rule or the owner (its status `denied` or `notDone`; agent-loop.md B.1) counts as
  refused, not failed: by the call's status, never by the words of its result (a tool whose own output begins with "not executed"
  ran).
  "Ran: no tool calls." when none ran; no "Still open" line without open items. A turn cancelled during the last request stores no
  account (it ends cancelled, as any cancelled turn). The account streams to the page in every turn (`textDelta`, so an open page
  shows it without a reload). Voice and Telegram do not say or send it: the turn's text (what live voice and Telegram use) holds the
  model's own words at the limit and not the account, pipeline voice skips the account's one delta (`kagent_core::agent::
  is_limit_account`, its first line), and all three say the model's words, if any, and then one short line, "Stopped at the request
  limit of N model requests; what was done and what is open is in the conversation." (`kagent_core::agent::short_ending`); the
  account is in the conversation. "Continue" goes on after the limit (api.md section 21). The turn still ends failed with the same error, and a
  subagent's report is the model's answer followed by the account. Not added when the spend guard ended the turn (its ending is the
  answer, spend.md section 3.3).
- **A child works with the worker model** (replaced 2026-12-12, `agents.md` section 2a, plan T8): the conversation's model plans and
  briefs; a job whose call and profile name no model runs on `agents.workerModel` when it is set, and on the conversation's model
  only while that setting is empty or when the job is marked `strong`. The child's session still has no choice of its own
  (`picker.md` section 4.2). A workflow worker keeps its role's model.
- **The shell says how long it may wait.** `shell`'s schema has `timeout_ms` (default 30,000, at most 120,000; the loop always read
  it), and its description sends a wait for a background task to `task_output` with `wait_sec` instead of `sleep`: every `sleep 30`
  of the session above timed out.
- **Two writers, one file.** A call of a parent session that names a file (`write_file`, `edit_file`) which a **running** child of
  that session touched gets a note of the daemon before the next request (`NoteKind::Clash`, one per path, 10 requests between two):
  "A running subagent \"<title>\" (agent <id>) touched <path> too: its version may replace yours, or yours its. Wait for it with
  agent_wait, or stop it with agent_stop, before you read or change that file again." It informs; it never refuses.
  (`PluginProcessor.cpp` of the session above was written five times by three writers, and the earlier versions were lost.)

## 6. Prompt caching and the stable prefix (v0.0.3, 2026-12-12)

Why: one conversation cost about 64 USD in a day: 26 requests to `claude-fable-5-2` each resent 236 to 272 thousand tokens at the
full input price, because no request carried a cache marker, and the start of each request changed anyway (a clock line per minute,
a tools line and a tool set that changed with the hint). Facts: `plans/facts-anthropic-caching.md` (from the API's documentation,
not recorded). The cache is a prefix match over `tools`, then `system`, then `messages`: one changed byte early in a request makes
everything after it a miss.

### 6.1 The provider's `caching`

A provider has `caching` (`config.md` section 4): `anthropic` (KAgent sends `cache_control` markers), `auto` (KAgent sends nothing;
the provider caches by itself, as DeepSeek and the OpenAI style providers do) or `off` (nothing is sent either; the owner says the
provider must not be relied on for it). Absent: `anthropic` for a provider made from the `anthropic` template or whose base URL's
host is `api.anthropic.com`, `auto` for every other one, also those that speak the anthropic-messages shape (DeepSeek, gateways):
a gateway is never sent a field it did not ask for. Markers are sent only for a model whose API type is anthropic-messages.

### 6.2 The body with `caching: anthropic`

- `system` is an ARRAY of text blocks: block 1 the static prompt (the same for every request of every conversation while the
  settings, the model and the enabled tools stay), block 2 the session's part (`AgentConfig.session_prompt`: the date, the skills
  index, the memory block; then the folder's block and its `AGENTS.md`, a subagent's job block, a skill named with `/name`, the plan
  blocks). An empty block is left out. The marker `cache_control: {"type": "ephemeral"}` stands on the last system block (it
  caches the tools and the system together).
- One marker on the last content block of the last message (it moves with the conversation; the previous request's marker is the
  entry this one reads).
- The previous request's last message is known to the loop (`ModelRequest.layout.previous_end`, the index of that message in this
  request, when the history before it is the same: not after a compaction or a trim). When the messages appended since it are more
  than 15 positions (a run of consecutive `tool_use` blocks is one position, a run of `tool_result` blocks is one, every other
  block is one), one more marker stands about every 15 positions after it, at most 2. An intermediate marker stands only on a
  block of a user message (text or `tool_result`), never on an assistant message (its thinking blocks are left as they were).
- A marker never stands on a `thinking` or `redacted_thinking` block. Never more than 4 markers in a request.
- With `auto` and `off`, `system` stays one string and no `cache_control` is sent anywhere.

Thinking blocks: the API binds a replayed thinking block to the `system`, the set of tools and every message before it; adding,
moving or removing markers keeps them valid (the API reference, "preserved thinking"). What KAgent does with them and with its
edits of earlier messages is section 6.6.

### 6.3 What keeps the prefix the same

- **No clock in the system prompt.** The date (day resolution, with the zone and its UTC offset) is in block 2: "Today: Saturday
  2026-12-12 (Europe/Ljubljana, UTC+01:00)." The time of day is a daemon note (`agent-loop.md` C.2, kind `clock`): "Local time
  now: 14:32 (UTC+01:00)." at the first request of each turn and again when 15 minutes passed since the last one of the session. It
  is stored like every note, so the history stays append-only (a reminder that is sent once and then left out of the next request
  would change the history and invalidate later thinking blocks).
- **No tools line.** The system prompt no longer lists the declared tools (they are in `tools`). In `core` it keeps the sentence
  that names the topics of the other tools and how to find them (`agent-loop.md` D.5).
- **The declared set only grows** within a conversation until the next compaction, ordered by name (`agent-loop.md` D.1). A
  window under 32,000 tokens (or unknown) keeps the behaviour of before: a small model cannot afford tools that stay.
- **Stable JSON.** Tool definitions serialize with their keys in a fixed (sorted) order: `serde_json` without `preserve_order`
  (a test serializes the same tools built in two insertion orders and compares the bytes).
- **Recalled memories are a stored note** (v0.0.3, 2026-12-12; `memory.md` section 2): block 2 keeps the core memory files; the
  memories related to the owner's message are a daemon note stored after it, given once while a copy is in what the next request
  carries, under the project rule at every request. Block 2 now changes only with the date (at midnight), an edited skill, folder
  or `AGENTS.md`, a setting, a named skill and plan mode.

### 6.4 Usage

`Usage.cacheWriteTokens` is `cache_creation_input_tokens` (anthropic-messages); `cacheReadTokens` stays `cache_read_input_tokens`;
`inputTokens` stays the whole prompt (section 4.1). The view's `last` and `total` gain `written`; the card's tokens row says the
prompt's three parts: "↑ 84.9K (80.0K read from cache, 4.1K written to cache, 800 uncached)", each part shown only when not 0
(the uncached part only when one of the other two is). `usage.sqlite` stores both (`config.md` section 15, `usage.md` section 2).

### 6.5 Tests

Adapter: the body with `anthropic` (system array, the marker places, an intermediate marker after more than 15 positions, never more
than 4 over several shapes, never on a thinking block), no `cache_control` anywhere with `auto` and `off`, the default of `caching`
per provider, usage with cache write tokens (fixtures from documentation, not recorded). The guard (`kagent-providers/tests/
cache_prefix.rs`): a scripted model runs three owner turns (the first hints a group, the second does not and makes a tool call whose
result is appended, the third), each request is rendered as the anthropic body, the markers are stripped, and each request's tools,
system and messages up to the previous request's last message must be a byte prefix of the next request's; the same conversation on a
window under 32,000 must break it (the old behaviour, so the test can see a break); each of its turns recalls a different memory and
the system text stays the same. Core: the declared set grows, is ordered by name and is reset by a compaction; the clock note; two turns
with different recalled memories have a byte-identical system text and the memories in a stored note, given once, and a note goes
only with what the project rule allows now (`tests/stable_prefix.rs`). kagentd: the prompt has no clock and no tools line, block 2 has
the date; the block holds the core files only and the note reaches only the models the rule allows, also after a switch
(`memory/recalled_tests.rs`). Section 6.6: one test per rule in `anthropic_thinking_tests.rs` (the models, an empty block only to
Anthropic's API, the reducer keeps every signed block and the digest, an append-only history keeps every block, a changed system or
tool set drops the earlier blocks, only a leading run, a kept tail after a summary, a model without the check and another provider as
before), `client/tests.rs` (which models take no edit) and `tests/history_t5.rs` (no shortened payload for such a model).

### 6.6 Replayed reasoning and edits of earlier messages (v0.0.3, 2026-12-12)

Facts: the API reference bundled with Claude Code 2.1.345, `shared/model-migration.md` ("Thinking output on Claude Fable 5.1",
"Breaking change 3: thinking blocks are preserved only in the conversation that produced them" with its three-step check, its table
of append-only forms and its compaction shapes, and the sections of Opus 5.5, Sonnet 5.5, Haiku 5.5 and Fable 5.2),
`shared/prompt-caching.md` ("Mid-conversation system messages", "Invalidation hierarchy") and `shared/preserved-thinking-migration*`.
From documentation, not recorded: no request of KAgent was sent to check any line.

**What the documentation says.**

| Rule | Models | Sentence |
|---|---|---|
| R1 Pass every thinking block back unchanged, empty ones and `redacted_thinking` included; do not strip them yourself | every model of Anthropic's API that returns them | "pass each thinking block back exactly as received - including blocks whose `thinking` text is empty"; "Don't strip thinking blocks yourself either ... removing them can trigger ordering/signature 400s" |
| R2 A block is valid only while `system`, the set of tools and every earlier message are unchanged since it was made (the history-editing check) | Fable 5.1 / 5.2, Mythos 5.1 / 5.2, Opus 5.5, Sonnet 5.5, Haiku 5.5 | "editing earlier turns invalidates every later thinking block"; on Fable 5.2 and Mythos 5.2 "it is a 400 for every account", on the others it "might or might not get a 400" |
| R3 What stays valid: an append-only history; removing a leading run of blocks (oldest first), a trailing run, or all; reordering tools; markers | the same | "removing a *leading* run of thinking blocks, oldest first ..., a trailing run, or all of them"; "it costs the reasoning, not the validity of the kept blocks" |
| R4 Keep-tail compaction: strip the thinking of the kept turns | the same | "strip the thinking blocks from the retained turns (text and tool calls can stay) or set `drop_block`" |
| R5 The API drops by itself what the model cannot read (another model, another account), unbilled | all | "the API drops it before the model sees it: the request succeeds, the dropped block doesn't count toward `input_tokens`" |
| R6 Earlier-turn thinking on older models is dropped by the API itself | earlier Opus and Sonnet, Haiku through 4.5 | "that same request strips previously-cached thinking blocks from context" |

No page says that thinking of turns before the latest owner message may be left out to save tokens on any model: R1 says the
opposite, so KAgent keeps replaying it on Anthropic's API (the 19 percent of the VST session was DeepSeek's reasoning).

**Every edit KAgent makes, and what it does now.** "Check models": the models of R2, on Anthropic's own API (the `anthropic`
template or the host `api.anthropic.com`, `ProviderEntry::is_anthropic_api`; the owner's `caching` does not change it). A model the
pages do not name either way counts as a check model (the cautious side).

| Edit | Thinking (check models) | Cache | Now |
|---|---|---|---|
| Old tool payloads shortened (4.3) | invalidates every later block (R2) | lost from the edit at each step | **off** for check models: old payloads go whole. Cost: the old payloads are resent (at the cache read price while the cache is warm) and compaction comes sooner |
| Images older than the last 6 messages turned into their descriptions (`vision.md` section 2) | invalidates (R2: "replaced by a placeholder") | lost from that message | **off** for check models when the model reads images: every image stays pixels. Cost: an image's tokens in every request |
| Keep-tail compaction, and a trim (`compaction.md`) | the kept turns' blocks fail (R4) | reset anyway | the kept turns go without their thinking (R3, R4), by the guard below |
| `system` changes (the date at midnight, a skill, the folder's block, a setting, plan mode) and tool set changes (the declared set grows, the last request at the limit and a JSON answer have no tools) | invalidate every block made before (R2) | lost | the blocks made before the change are not sent (a leading run, R3), by the guard below |
| Thinking blocks with empty text (the default `display: "omitted"`) and `redacted_thinking` were dropped when stored | R1 | - | **kept** and sent back unchanged to Anthropic's API (all its models); other providers as before (DeepSeek's endpoint refused an empty one) |
| Recalled memories withheld from a stored note when the scope changed (`memory.md` section 2) | an edit (R2) | lost from the note | kept: security first; only when the scope changed |
| Notes | none: stored once, never changed | kept | unchanged |

**The guard** (`kagent-providers/src/adapters/anthropic_thinking.rs`). For a check model the adapter keeps, with the thinking blocks
of an answer, the SHA-256 of the prefix the request had (`system`, the tools as a set sorted by name, and every body message with
its thinking blocks left out), as an element `{"type": "kagent.prefix", "sha256": ...}` of `provider_state` that is never sent.
Before each request it computes the same digest at each assistant message that carries blocks; every block up to the LAST one whose
digest differs (or is missing: an older daemon, another provider) is left out, so only a leading run is ever removed (R3) and the
history the API sees stays valid. Within a conversation that does not change, every block goes back as it came. Cost: the reasoning
of the blocks left out, and the cache from the first of them, once per change. Not used: `prefix_mismatch_behavior` and the
`thinking-binding-controls` beta (a beta header the owner's gateways may refuse), mid-conversation `role: "system"` messages.

**Left as before.** DeepSeek's anthropic endpoint and every other provider (OpenAI style, Gemini, Ollama): no spec of this repository
says otherwise. A block with text is replayed there, an empty one is not, nothing is bound, every edit of section 4 is made.

**Open** (the documentation does not settle them; the behaviour is left): the order of blocks inside one assistant message (KAgent
sends its thinking blocks first, then one text block, then the tool calls; the API returns progress-update thinking blocks between
tool calls: "sends each assistant turn back exactly as returned" is the condition, and whether the check sees the order of blocks
within one message is not stated); a block of another provider replayed to Anthropic's API on a model without the check ("A tampered
or undecryptable signature is a different failure ... always a 400").

## 7. What the view counts, and what a GET may not do

- The sentence that names the session's mark (section 4.10) is inserted into the system text after the view is built, so the view
  adds its length to the `system` part (the section `mark`). The mark itself is never in the view; a GET makes none.
- The estimate takes the conversation's own model (`apply_job`, the conversation's choice) for the window and for the history rule
  of section 6.6, not the global chat model.
- `GET /api/sessions/:id/context` with no kept view changes nothing. The config is read with `TurnContext.estimate`, so no recall
  scope and no pending recalled memories are written: a GET while a turn starts must not drop that turn's recall.

## 8. The detail

`GET /api/sessions/:id/context?detail=1` answers the view of section 2 plus `groups` and `notSent`. The plain GET and the event
`contextUsage` carry neither. The detail is made with the view of each request (lengths only; the only texts kept are the labels) and
kept and dropped with it; without a kept view the estimate makes it too.

```
groups:  [{part, items: [Item]}]
Item:    {id, label, chars, tokens, count?, index?, note?, leave?: {kind, name}, children?: [Item], more?: {count, chars, tokens}}
notSent: {tools: [{group, count, chars}], skillsByName: [name], shortened: {count, chars}, leftOut?: [{kind, name, label}]}
```

One group per part that the view lists. `index` is the STORED index of a message (the identity of `fork.md` section 3). `note` is a
short dim text ("shortened", "of the first 212 messages", "cut at 4,000 characters"). Text taken from messages (the first 80
characters of a message or of a tool input) goes through the daemon's redactor and `secrets::scrub` and is one line. It is data.

**Rules.**

- The items of a part add up to the part, in characters and in tokens.
- The tokens of an item are its share of the part's tokens by characters, the rounding to the largest item: an estimate, also when
  the total is measured.
- Where the children and `more` of an item add up to its characters, their tokens add up to its tokens. The children of `system`
  items leave out headings and do not have to.

| Part | Items (`id`) | Children |
|---|---|---|
| `system` | one per section of the system text: `rules`, `date`, `skills`, `memory`, `codeGraph`, `job`, `folder`, `agentsMd`, `suffix`, `planMode`, `plan`, `mark` | `skills`: one per skill line, and "names only: N"; `memory`: `user.md`, `machine.md`, the memory map |
| `tools` | one per group (`tools::group_of`); an MCP server is its group `mcp__<server>` | every tool with its size |
| `summary` | `summary`, note "of the first N messages" | none |
| `messages` | `owner`, `assistant`, with `count` | the 10 largest of each with `index` and the start of the text; the rest in `more` |
| `toolIo` | one per tool name (`count` = calls) | the 10 largest calls, each the input with its result: `index` of the result, label = the call's main argument (below); note "shortened" when section 4.3 cut the result; the rest in `more` |
| `reasoning` | `reasoning`, `count` = answers that carry reasoning | none |
| `notes` | `recalled`, `taskNote`, `reports`, `watch`, `other` | `recalled`: one per entry; `reports`: one per report with `index` |

**Labels.** A call's label is its main argument as plain text, one line, without the tool name: the string value of the first of
`path`, `file`, `command`, `query`, `url`, `name`, `pattern` in its input, else its first string value, else the input as compact
JSON. A value that starts as a path (`/`, `~/`, `./`) and is too long keeps its end ("...notes/big-file.txt"), any other keeps its
start. A value under another key is "[removed]" when the key's name marks it as a secret. An assistant message with no text that
calls a tool is "(tool call only)"; a message with nothing is "(no text)".

**Not sent now** (`notSent`, no share of the parts): `tools`, the tool groups the session may use whose tools this request did not
declare (`core` declaring, the window budget, the last request at a limit); `skillsByName`, the skills the index names without a
description; `shortened`, how many payloads section 4.3 cut and how many characters are left out.

**What can be left out** (section 10). An item that can be left out carries `leave`: `kind` is `toolGroup`, `mcpServer`, `tool`,
`skill` or `memory`, `name` is exactly what the `PUT` takes in the list of that kind. These items have it: the groups and tools of
`tools` (never a tool the loop needs, nor a group that holds one), the skill lines of `system`/`skills` (not "names only") and the
entries of `notes`/`recalled`. Nothing else has it. `leftOut` (left out of the JSON when empty) is the conversation's own
`contextOff`, one entry per name in the order groups, servers, tools, skills, memories: what is left out is not in the request any
more, so this is where the owner finds it to put it back. What a parent left out is not listed in a child.

The system text is assembled by one function for the turn and for the estimate (`agent/system_text.rs`); it keeps the length of
every section. The bytes sent to the model are not changed by this.

## 9. Tests

Rust: `Usage` from each adapter's fixtures (anthropic with `cache_read_input_tokens` in `message_start` and in `message_delta`, OpenAI
with `cached_tokens` and `reasoning_tokens`, DeepSeek's `prompt_cache_hit_tokens`, Responses, Gemini); `message_chars` counts
reasoning; the parts of a request and the split of a measured count (the parts add up); the totals; `maxContextTokens` in
`should_compact` (a million-token window compacts at the cap; 0 does not cap); the saved result (the cut sizes and character boundaries, the pointer line, redaction before saving, the permissions, `read_file` by the owner and its subagents, refusal for another session, removal with the session, three results of 40,000 bytes stored under 10,000 together), the re-read (same range, a changed file, another range, after shortening, after a compaction), the repeat note (the third call, differing outputs, a mutating call, a polling tool); the shortening (old and recent messages, the step,
an error result left alone, the stored session unchanged); the hint skips a report; the task file's order, the note rendered for its
size, a path kept and a key removed, a near-duplicate note replaced, no second copy while one is visible; `agent_wait` with no ids
skips a delivered report; `budget_calls` sets the limit; the last request at the limit has no tools and its answer is the child's
report; at the limit of a chat turn (`tests/limit_loop.rs`, a scripted model that searches with a new argument every request and
never answers) the requests-left note comes once at three quarters, an empty last answer with a dropped call is asked again once with
the second note, the daemon's account (counts, failures, open items, no tool output) follows the model's words in the last message and
is streamed, and
the error stays "stopped after N model requests (max iterations)"; two empty last answers, and an empty answer earlier in the turn,
still end with the account and never with "the model gave no answer"; a cancel during the last request stores no account; "Continue"
starts a turn with a fresh budget whose first request has the go-on note, stored by that turn (a retry that starts no turn stores none,
`agent/tests_last_turn.rs`); a voice and a Telegram turn stream the account to the page once and keep it out of the turn's text, and
only that delta is `is_limit_account`; refusals are counted by the call's status (`agent/limit.rs` unit test: a project rule's
refusal with its own words is refused, a tool's output that begins with "not executed" ran); kagentd: live voice and Telegram say the
model's words and then the short line (`live/brain.rs`, `bots/telegram/tests.rs`); a job without a model gets the parent's choice; a running child that touched a file is a clash for its parent, and one
that ended is not; the clash note comes once per path after its cooldown. kagentd: `GET /api/sessions/:id/context` (an estimate for
a session that never ran, the kept view after a turn, 404). Web (`scripts/test-context-web.py`, mocked API): the ring's fill and
colours, the card's rows, the legend's percentages and "<1 %", the number format, the event updating it, "Compact conversation",
dark and light.

The detail: the system text is byte for byte what it was for a plain chat, `core`, a subagent's job, a folder with `AGENTS.md`, plan
mode, an approved plan and a skill named with `/`; for a request with every kind of message each group adds up to its part; the event
and the plain GET have the fields of section 2 only; `?detail=1` answers for a kept view and for an estimate; the three rules of section 7.

## 10. Leaving things out of one conversation (security work)

The owner can leave a tool group, an MCP server, one tool, a skill or a recalled memory out of ONE conversation. The global switches
stay in Settings.

**Stored.** `SessionMeta.contextOff` (`config.md` section 19): `{toolGroups, mcpServers, tools, skills, memories}`, each a list of names. It
is saved with the conversation, so it holds after a restart; a fork copies it. `mcpServers` holds server names (the group `mcp__<server>`),
`tools` any registered tool name (`mcp__<server>__<tool>` or a tool of KAgent), `toolGroups` a group of KAgent's own tools. The file is read
tolerantly: a key this build does not know is skipped and the lists it knows hold, so a file of a newer build does not make the conversation
vanish. The body of the route is strict (an unknown key is 400).

**A list that cannot be read.** A conversation, or a parent of it, without a meta file leaves nothing out. A meta file that is there and
cannot be read is not that: every call of the conversation is refused with the reason ("what this conversation leaves out could not be
read ..., so no tool runs"), and no subagent, coder or run starts from it. The read is tried again at the next call.

**Declaration.** A request of the conversation declares none of the tools left out, `tool_search` does not find them, the static prompt has
no "more tools" topic for them and none of the rules that depend on a tool (subagents, coders, workflows, tickets, web search, settings, the
code graph), nor the what's-new rule when the skill `whats-new` is left out, and the skills index (the names-only line too) does not list a
skill left out. The fixed working rules are the same for every conversation: they name `shell`, `open`, `focus_context`, `media`, `message`,
`ui` and `skill_save` also where those are left out; a call of one is refused all the same. The kept declared set of the prompt cache
(section 6.3) starts again after a change, so a removed tool does not come back from it. The kept context view is dropped, as after a
compaction.

**Execution (the enforcement).** A call of a tool left out is not run and raises no permission question, from the model, a subagent, the
live voice model and a hook that rewrote its input alike. Its result is an error that says `This tool is left out of this conversation by
the owner. Do not call it again: use another tool or tell the owner.` These refusals count as results of the call: a fourth identical one in
a turn is answered by the rule against repeats (`agent-loop.md` I.3). `load_skill` of a skill left out is refused with the same words. A
message of the owner that names a skill (`/name`) still loads it: that is the owner's own act. The error of `load_skill` for an unknown name
does not list the skills left out.

**Live voice.** The list is read when the voice session connects: the live model is declared none of the tools left out, and a tool that
was not declared does not run. A tool left out while the session is open is refused before anything else is done for the call: no
lookup, no precheck, no question out loud (also not for a screen look, a root action, a change of the network guard or a call after
noise), no card and no root run. The answer is `denied` with the sentence above.

**Delegation** (`agents.md` section 2c: a child never holds more than its parent).

- A subagent is held to what its parent leaves out, at every call, through the whole chain of parents, as it is now (putting something
  back frees the running child too). Nothing is copied into the child.
- A coding agent reaches the web and the MCP servers of its own configuration without KAgent seeing it. For this test one that is not a
  research run therefore counts as holding `web` and every `mcp__*` group too, beside `files` and `shell`.
- A coding agent and the workers of a workflow run started by `workflow_run` cannot be held to it at execution (their tools are not this
  conversation's, or their sessions are not its children). `coder_run` and `workflow_run` are therefore refused before anything exists when
  a tool left out belongs to a group that agent or worker holds (a research run and a profile without `toolGroups` hold every group). Skills
  left out do not refuse them. `workflow_message` to a run
  that holds one, and the own words of `workflow_answer`, are refused the same way.
- **A scheduled task carries the list.** The `tasks` tool's `add` and `update` store on the task all that the calling conversation leaves
  out, its parents' too: tools, groups, servers, skills and memories (`Task.contextOff`, `automations.md` section 1). Every session of a run
  of that task has it as its own `contextOff` from before its first turn, whoever asks for the run, after a restart too; a task that keeps
  one session gets it added there before each run. A change from a conversation only adds to the stored list, never takes from it; the owner
  who wants a task without the list makes it in the window. It is stored for a reminder too, which runs no tool, because `update` can make
  it an agent task. A task the owner makes in the window stores none, and no request or tool input can set the field.
- **Tickets start work too.** The desk plans a ready ticket at once with a coding agent in a session of its own. While the conversation
  leaves out a tool, group or server, the `tickets` tool therefore refuses: `add` of a ticket the desk would plan (kind `project` or
  `machine`, unless its state is `backlog`, which waits for the owner's click), `add` and `update` of a `self` ticket (the self queue
  plans those without a click), `review` and `plan_todo`. Notes, `list`, `close` and changes of other tickets go on.
- What the owner starts (a run from the board, a schedule, a trigger, a ticket he hands off by voice in his own words) is not held.

**Recalled memories** (`memory.md` section 2). A memory named in `memories` is taken out of every stored note of recalled
memories of a request (also the estimate a `GET` makes), as the project rule withholds: the entry goes, a note with none left is
not sent, the model is told nothing, and the stored note is never changed, so "Put back" brings it back. It is not recalled again in
this conversation: not into a new note and not into the context of a live voice connection. A subagent's requests leave it out
like its parent's. The memory store is not changed: this is not "forget".

A memory left out is NOT refused at execution. Leaving it out only stops the daemon from adding it on its own: the memory tools
still answer when the model asks for it by name or finds it by a search, the memory map still names it, the two core files cannot
be left out, and a coding agent's job text keeps the project's memories.

**Never left out** (the loop needs them; a request that names one, or a group that holds one, is refused with 400 and the reason):

| Tool | Why |
|---|---|
| `todo_write` | the daemon's notes ask for the todo list and the task file is made from it |
| `todo_read` | the list is read back after a compaction |
| `plan_exit` | plan mode can only be left through it |
| `ask_owner` | the model's way to put a decision to the owner |
| `tool_search` | without it, a `core` declaration cannot find the other tools |

The group `agent` holds them, so it is refused as a group; its other tools can be left out one by one. A meta file that names a
protected tool all the same is ignored for that tool.

**Route** (`api.md` section 6): `GET` and `PUT /api/sessions/:id/context/off`. A name that does not exist is refused (400, the name in the
message); a name already saved stays accepted, so a removed server or skill does not block the next change. A change while a turn of the
conversation runs is refused (409). Only the owner changes it: the route takes the owner's token (a paired phone needs a Step-up), no
agent token, capture key or MCP route reaches it, and no tool writes the field.

**Not covered.**

- Leaving `shell` out is not containment. `terminal` (group `desktop`) can type into a terminal window, for example. It keeps a tool out
  of the conversation; it does not lock the machine against the model.
- The file of a left-out skill can still be read with the file tools.
- The meta file on disk has the protection `planning` has: it is in a protected folder, so the file tools and the shell writes KAgent
  recognises ask with a card. An edit of it acts only after a restart.
- A coding agent or a workflow run that was already going when something was left out goes on as it was started.
- A task the owner made, run by hand from the conversation (`tasks` with `run` or `resume`), runs as the owner made it.
