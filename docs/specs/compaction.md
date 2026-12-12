# Spec: context compaction and session digest (S22)

Today a long conversation loses its oldest messages: `context::fit_to_budget` drops
them at user-message boundaries and tells the model only how many were omitted. The
model then answers without what was said earlier. Compaction replaces the dropped part
with a summary that is kept with the session.

## 1. When

- Where `fit_to_budget` runs today: before each model request in `turn_loop`.
- Soft line: when the request's estimate passes `compaction.thresholdPct` percent of
  the window (default 80), the oldest whole user turns are summarized back to
  `thresholdPct - 20` percent (60 by default), so the next compaction does not fall
  due on the following turn.
- Hard line: when `fit_to_budget` would still drop messages after that, everything up
  to its cut point is summarized too.
- Summarize when the model's window is 32k tokens or more, or `fastModel` is set and
  resolves. Otherwise (a small local model, no fast model) there is no soft line, and
  the hard line keeps today's behaviour, trim with the note: a 7B model summarizing
  inside a 16k window is slower and worse.
- 32k is 32,768 tokens; an unknown window never trims or compacts.
- The soft line works on `min(window, compaction.maxContextTokens)` (`context.md` section 4.2): a window of a million tokens is
  summarized at 160,000 with the defaults, not at 800,000. The hard line keeps the real window, and the reserve for the summary
  is of the real window. `0` switches the cap off; 32,768 to 4,000,000 otherwise.
- `compaction.enabled=false`: always trim.
- The soft line brings the estimate plus what the provider last counted beyond it back
  to `thresholdPct - 20`, and only when that makes the request smaller. At the hard
  line room for the new summary is reserved; with a summary `fit_to_budget` cuts among
  the turns after it.
- Capacity error from the provider mid-turn: compact once and retry the same model
  once; only then switch to `fallbackModel`. The compaction is everything before the
  last user message; with `compaction.enabled=false`, nothing to summarize, or a failed
  summary, the fallback comes at once.
- A provider that cannot be reached at all (connection refused, a DNS failure, a timeout
  before any byte, HTTP 502/504; a 503 is `busy` as before): no compaction (it would not
  help), the fallback at once, with the notice class `down` (`notices.md`). A break in the
  middle of an answer, and class `other`, stay without fallback.

## 2. What is summarized

- Everything before the cut point that `fit_to_budget` chooses, plus the previous
  summary when there is one.
- The cut never separates an assistant tool call from its results (existing rule).

## 3. Summary request (`kagent-core/src/compact.rs`)

- Model: `fastModel` when set and resolvable, else the chat model. No tools.
  `max_output_tokens` 4000 (`SUMMARY_OUTPUT_TOKENS`, context.md section 4.2): the 1200 words it asks for, and room for a reasoning
  model's thinking, whose 1500 once cut the summary mid-sentence.
- System text of the request:
  "Summarize the conversation so far for an assistant who continues it without the
  original messages. Keep, in third person and in the language of the conversation:
  facts established (names, paths, numbers, commands and their results), decisions and
  their reasons, what the user asked for and corrected, what was tried and what
  happened, open tasks and todo items, approvals given or refused. Leave out greetings
  and repetition. At most 1200 words. Output the summary only."
- Messages: the summary so far as a first user message ("Summary of the earlier
  conversation:"), then the messages to compact, each tool result cut to 1500 chars,
  then one user message "Summarize the conversation above now." (a request that ends
  with an assistant answer gets an empty answer from the local model).
- Failure (error, empty text, cancel): trim instead, log a warning. A failed summary
  never fails the turn.

## 4. Storage and use

- `SessionMeta.summary` and `summaryUpto` (config.md section 11), written with
  `save_meta` before the request that uses them. `summaryUpto` is the number of stored
  messages the summary covers.
- Every later request is: system, one synthetic user message "Conversation so far
  (summary of the first N messages):" plus the summary, then the stored messages from
  index N on, trimmed by `fit_to_budget` when still too long. The synthetic message is
  never written to the session file.
- The summary counts toward the budget (chars/3). For a window under 64k tokens a
  summary is cut at 4000 chars, at a sentence boundary.
- Manual: `POST /api/sessions/:id/compact` and `/compact` in chat summarize everything
  before the last user message and return `{summary, keptMessages}`. Fewer than 4
  stored messages -> 400, also with nothing before the last user message and no summary
  yet; by hand it runs whatever `compaction.enabled` and the window are; a failed
  summary -> 502. `/compact` is a built-in command, not a skill.
- `fastModel` gets its first consumer here. The picker for it comes with S19 (Models,
  "Roles").

## 5. Digest for other features

- `SessionStore::digest(id, max_chars)` returns a String: the summary when there is
  one, else the last user message and the last assistant message with text, as
  `User: ...` and `Assistant: ...` lines, each cut to 600 chars, oldest first;
  `max_chars` caps the whole text. Users: voice (`voice.md` section 4) and subagent
  hand-offs (`agents.md` section 2).
- Plan mode re-injects the approved plan after compaction (`plan-todo.md` section 2).

## 6. Token estimate

- The chars/3 estimate stays. One calibration is added: after each model response the
  loop records the response's prompt token count (`ModelResponse.usage`) as the
  session's `last_input_tokens`. The trigger compares `max(estimate, last_input_tokens)`
  with the window. A provider that reports no usage leaves the estimate alone.
- `last_input_tokens` is the whole prompt: adapters that count a cached part apart add it back
  (`context.md` section 4.1). With DeepSeek's anthropic endpoint it was the uncached remainder (under 300 tokens for a prompt of
  150,000), so the soft line never fired and only a 429 started the one compaction of the VST session.
- The estimate counts replayed reasoning (`provider_state`) too (`context::message_chars`): it was 38 percent of that session.

## 7. Tests (no root, no network)

- `compact/tests.rs`: `should_compact` table (79 percent of the window -> nothing; 81
  percent -> compact back to 60 percent; a small window without a fast model -> trim; a
  small window with a fast model -> summarize; disabled -> trim; a cut never separates
  a tool call from its results); the cap (`maxContextTokens`: a million-token window
  summarized at the cap, 0 is no cap, `compact_at`); the request builder puts the old summary first, cuts
  tool results and ends with the user message; a long summary is cut at a sentence.
- `session.rs`: `summary` and `summaryUpto` round trip; old meta loads.
- `context.rs`: with a summary the request is [summary message] + messages from N;
  without one it is unchanged.
- `tests/compaction.rs` (scripted model; the rig is in `tests/common/mod.rs`): a
  history that overflows a 32k window causes one summarize call and a request that
  starts with the summary message; a failing summarize call falls back to the note; a
  capacity error compacts before the fallback model is used.
- `kagentd/src/compact_api.rs`: manual compact returns the summary; under 4 messages
  -> 400.

## 8. The task file (v0.0.3)

A compaction first writes the conversation's task file (`<sessions>/<id>.task.md`: goal, steps done, open items, notes, files touched),
and the first request after it carries the file as a note of the daemon (`NoteKind::Task`), so the model re-reads where it is and does
not redo a step. Notes are dropped from what a summary is made of, as before; the file is the memory of the work. Found tools
(`tool_search`) are forgotten at a compaction. See `agent-loop.md` sections D.2 and E.

Since `context.md` section 4.5: the note is rendered for its own size (3,000 characters, the open items and the notes stay, the
oldest steps go), it is not given while a copy of it is in what the next request carries (the VST session carried 13), and the
task file's sections are ordered open items, notes, files, then the done steps. Section 4.3 shortens the old tool payloads of every
request; the stored session is never changed.
