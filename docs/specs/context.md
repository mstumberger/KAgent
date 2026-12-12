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
| `reasoning` | Reasoning | replayed reasoning of earlier answers (`provider_state`: thinking blocks) |
| `notes` | Notes and reports | notes of the daemon (`via: note`), reports of subagents and background tasks (`via: agent`), the screen watch |

A part with no characters is left out. `context::message_chars` counts `provider_state` too (it did not: trimming and the
compaction trigger missed about a third of the session above).

## 2. The view

```
ContextUsage {sessionId, model, window, compactAt, used, measured, parts: [{id, label, chars, tokens}],
              tools, messages, last: {input, cached, output, reasoning} | null,
              total: {requests, input, cached, output, reasoning, costUsd}, at}
```

- `window`: the context window of the model the request went to (`AgentConfig::context_tokens`); 0 is unknown.
- `compactAt`: the tokens at which the soft line of compaction summarizes: `min(window, compaction.maxContextTokens) *
  thresholdPct / 100` when compaction is on and a summary can be made (`compaction.md` section 1); 0 when it never does.
- `used`: the provider's count of the request's prompt (`Usage.inputTokens`, the cached part included, section 4.1) with
  `measured: true`; before the answer, or from a provider that reports none, the estimate `ceil(chars / 3)` with `measured: false`.
- `parts[].tokens`: `used` split by the parts' share of the characters (the provider's count sets the total, the characters only
  split it, as ZCode does); the rounding error goes to the largest part, so the parts add up to `used`.
- `tools`, `messages`: how many tools were declared and how many messages the request carried.
- `last`: the answer to that request: prompt tokens, the cached part, output tokens, the reasoning part.
- `total`: the conversation's sums over every model request of its turns (`SessionMeta.tokens`, saved with the meta at the end of
  each turn, so a restart keeps them); `costUsd` is the sum of the costs the answers reported, `null` when none did (`usage.md`
  section 9: never an estimate). A subagent's requests are in its own session.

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
Tokens     ↑ 84.9K (84.9K cached)  ↓ 1.0K (581 reasoning)      (the conversation's totals; a bracket only when not 0)
Context
[ segmented bar: one segment per part, its width the part's share of the window ]
41 %                                    200K
● System prompt   13 %    25.6K
● Tools           28 %    55.3K
● Messages        <1 %     1.6K
...
Compacts at 160K                       (when compactAt > 0)
Estimated: no answer measured yet      (when measured is false)
Compact conversation                   (POST /api/sessions/:id/compact, then the view is read again)
View usage...                          (Settings -> Usage)
```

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
- **A child works with the conversation's model.** A job whose call and profile name no model runs on the model the parent
  conversation chose (`SessionMeta.model`), else the chat model, as before. The child's session still has no choice of its own
  (`picker.md` section 4.2). A workflow worker keeps its role's model.
- **The shell says how long it may wait.** `shell`'s schema has `timeout_ms` (default 30,000, at most 120,000; the loop always read
  it), and its description sends a wait for a background task to `task_output` with `wait_sec` instead of `sleep`: every `sleep 30`
  of the session above timed out.
- **Two writers, one file.** A call of a parent session that names a file (`write_file`, `edit_file`) which a **running** child of
  that session touched gets a note of the daemon before the next request (`NoteKind::Clash`, one per path, 10 requests between two):
  "A running subagent \"<title>\" (agent <id>) touched <path> too: its version may replace yours, or yours its. Wait for it with
  agent_wait, or stop it with agent_stop, before you read or change that file again." It informs; it never refuses.
  (`PluginProcessor.cpp` of the session above was written five times by three writers, and the earlier versions were lost.)

## 6. Tests

Rust: `Usage` from each adapter's fixtures (anthropic with `cache_read_input_tokens` in `message_start` and in `message_delta`, OpenAI
with `cached_tokens` and `reasoning_tokens`, DeepSeek's `prompt_cache_hit_tokens`, Responses, Gemini); `message_chars` counts
reasoning; the parts of a request and the split of a measured count (the parts add up); the totals; `maxContextTokens` in
`should_compact` (a million-token window compacts at the cap; 0 does not cap); the shortening (old and recent messages, the step,
an error result left alone, the stored session unchanged); the hint skips a report; the task file's order, the note rendered for its
size, a path kept and a key removed, a near-duplicate note replaced, no second copy while one is visible; `agent_wait` with no ids
skips a delivered report; `budget_calls` sets the limit; the last request at the limit has no tools and its answer is the child's
report; a job without a model gets the parent's choice; a running child that touched a file is a clash for its parent, and one
that ended is not; the clash note comes once per path after its cooldown. kagentd: `GET /api/sessions/:id/context` (an estimate for
a session that never ran, the kept view after a turn, 404). Web (`scripts/test-context-web.py`, mocked API): the ring's fill and
colours, the card's rows, the legend's percentages and "<1 %", the number format, the event updating it, "Compact conversation",
dark and light.
