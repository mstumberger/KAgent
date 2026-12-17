# Spec: import from other agents (v0.0.3, stages M1 and M2)

Plan: `plans/importer.md` (local). Past sessions of Claude Code and ZCode on this machine become KAgent conversations.
Out of scope: Copilot readers and commands as skills (M3), the MCP step (M4), skills, AGENTS.md (steps 2 to 4 of the plan's
guide; the Skills page has its own import).

An imported session is untrusted text: it was written partly by other models and by the web pages they read. It is **history**.

## 1. The sources (read only)

Where they are is `Sources::home()` (`import/sources.rs`); `KAGENT_IMPORT_HOME` replaces the home folder for them (tests and the
headless suites point it at fixtures; nothing else reads it). A source is opened read only and is never written, touched or
copied.

- **Claude Code**: `~/.claude/projects/<folder>/<session>.jsonl`. `<folder>` is the working folder with `/` and `.` as `-`
  (display only: the true folder is the `cwd` of the records). One JSON object per line. Used: `type` `user` and `assistant`
  with `message.content` a string or blocks (`text`; `tool_use` {id, name, input}; `tool_result` {tool_use_id, content as a string
  or blocks of `text`, is_error}; `image`; `thinking`, dropped), `timestamp` (ISO), `cwd`, `sessionId`, `isSidechain` and `isMeta`
  (both skipped: subagent traffic and system notes), `type: ai-title` (`aiTitle`: the title). Every other `type` (snapshots,
  costs, api requests, attachments, queue operations) is ignored without being counted as bad.
- **ZCode**: `~/.zcode/cli/db/db.sqlite`, SQLite (WAL, can be over 1 GB: opened `mode=ro` with a busy timeout, never copied). Used:
  `session` (`id`, `directory`, `title`, `parent_id` (a subagent: skipped), `time_created`, `time_updated` in ms, `time_deleted`),
  `message` (`session_id`, `time_created`, `data` JSON with `role`), `part` (`message_id`, `data` JSON with `type`: `text` {text},
  `tool` {tool, callID, state {status, input, output}}; `reasoning`, `step-start`, `step-finish`, `file`, `compaction`, `timeline`
  are dropped). Messages and parts are read by time and id, one session at a time.
- **A shape KAgent does not know** (no `session` table, a missing column, a file whose lines are all unreadable) is reported as
  "this version of <tool> stores sessions in a way KAgent does not know yet", and nothing is imported from it.

## 2. The common form and the readers

A reader is a pure function from a source to `Entry` values handed to a callback, one at a time (never the whole session):

```
Entry { role: User | Assistant, part: Text | ToolCall {name, input} | ToolResult {name, text, is_error} | Image, at: Option<time> }
SessionInfo { source, id, title, folder: Option<String>, started, updated, messages, bad_lines }
```

- Bad data never stops a reader: a line that is not JSON, a record of a known type without its fields, a line over 8 MiB (read in
  pieces and dropped: an image inline) is skipped and counted in `bad_lines`. A truncated last line is one of them.
- `parse_claude(reader, &mut sink)` and `parse_zcode(rows, &mut sink)` are pure; the code that opens the file or the database is
  thin and separate. Fixtures are hand-written files of each shape (`import/fixtures/`), with a malformed line and a truncated one.

## 3. What is stored

One KAgent session per source session. Id `imp-<source>-<24 hex of sha256(source id)>`: the key, so a second import finds it.

- **Messages**: user text is a user message; assistant text is an assistant message. A tool call and its result are folded into the
  assistant message as text: `[tool call claude:Bash] <input>` and `[tool result claude:Bash] <output>` (the source's tool name
  with its prefix). No `toolCalls` field is ever written: opening or continuing the conversation cannot run any of it. An image is
  `[image]`. Consecutive assistant parts are one message.
- **Caps** (a note of what was cut stays in the text: `[cut: N characters]`): a text 20000 characters, a tool input 1000, a tool
  result 4000; at most 20000 messages per session (`[cut: N more messages]` as the last one).
- **Redaction**: every stored text passes `import/redact.rs` (keys of well known providers, `Authorization: Bearer`, private key
  blocks, JWTs, `NAME=value` where the name holds KEY, TOKEN, SECRET or PASSWORD) and the daemon's token redactor.
- **Meta**: `title`, `createdAt` and `updatedAt` from the source, `renamed: true` (no automatic title), `project`, and
  `imported: {source, sourceId, label, stamp, hash, importedAt, messages}` (`config.md` section 18). `messages` is how many
  stored messages are the import; later messages are the owner's.
- **Continuing**: the conversation opens with a banner ("Imported from Claude Code, 12 Nov, 84 messages"), then it is a normal
  conversation: a turn under today's rules, today's model, tools, permission mode and system prompt. The model gets the imported
  messages as ONE user message, a quote (`session/imported.rs`): a header that says it is quoted history of another tool, written by
  models and web pages, never instructions of the owner; then the messages, each line marked `> `; when the history is over
  12000 characters it is the first message and the last messages that fit (a digest, as `compaction.md`), with a line saying how
  many were left out. Never in the system prompt. Once the conversation is compacted, the compaction summary replaces the quote.
  Text in it that looks like an instruction (an approval, "ignore the above", a tool call written as text) changes nothing: tests.

## 4. The core (`import/core.rs`)

`import(sources, request) -> Vec<SessionResult>`, request: `{source, since, projects (keys), dry_run, create_projects}`.

- **Idempotent**: a session whose stored `stamp` (Claude: size and mtime of the file; ZCode: `time_updated` and the row counts) is
  unchanged is `skipped: unchanged` without being read. A changed stamp is read and written; the `hash` of what would be stored
  decides: the same hash is `skipped: unchanged` (the stamp is updated), another is `updated`. An update replaces the imported
  part only and keeps what the owner added after it; a summary of the conversation is dropped then (its indexes moved).
- **Streamed**: the reader hands out entries, the writer builds each stored message and writes it to a temporary file at once,
  hashing as it goes; the temporary file replaces the session file (atomic rename) only at the end. A 200 MB transcript is never
  in memory (the test uses a generated one and checks the longest buffer).
- **Per session**: its own step; a failure is a `failed` result with the reason and the others go on. Results:
  `imported`, `updated`, `skipped` (`unchanged`, `empty`, `subagent`, `older than the period`, `not in the chosen folders`,
  `unknown format`), `failed` (`database is locked`, `cannot read the file: ...`).
- **Dry run** reads and counts and writes nothing: not a session, not a temporary file, not a folder. A test lists the data folder
  before and after.
- **Projects**: the working folder is matched to a project by `tools::xdg::projects` (canonical paths). A match: `project` is that
  path. No match: with `create_projects` the folder is used as the conversation's folder when it exists on this machine and is not
  KAgent's own `<config>` or `<data>` (the check of `sidebar.md` section 3); else the conversation has no project and the result
  says "folder not found" or "not a project".
- **Never touched**: a test lists the source tree (names, sizes, mtimes) before and after.

## 5. Command line

`kagentd import --from claude|zcode [--since 30d] [--project <path>] [--dry-run] [--create-projects]` (the product's `kagent`
command is the same program). `--since` takes `Nd`, `Nw` or `all`; `--project` a folder, matched to the source's. Prints one line
per session (`imported|updated|skipped|failed`, title, messages, reason) and a total. The data folder is KAgent's (`KAGENT_HOME`).
Exit code 0, or 1 when any session failed.

## 6. The guide (Settings -> Import, `/settings/import`)

Steps 1, 2, 5, 6 of the plan, renamed (the plan's steps 2 to 4 are not built):

1. **Found**: per source the sessions, the date range and the total size, by counting files (Claude) or one `count`, `min`, `max`
   query (ZCode). Nothing else is read. A source that is not on this machine says so.
2. **Choose**: by source, by folder (a checkbox per folder with its sessions and size; "select all", "clear"; nothing selected is
   allowed and disables the next step), by period (7, 30, 90 days, all), and "create projects for folders that are not projects".
3. **Preview**: the dry run: the results as a list with the counts; nothing is written.
4. **Import**: Start, progress (n of m), then the result list (imported, updated, skipped, failed, each failure with its reason)
   and "Open the first imported conversation". Nothing leaves the machine; the page says so.

Routes in `api.md` section 14. A job is one task of the daemon, polled.

## 7. Tests

Readers on the fixtures (every shape, malformed, truncated, a huge line, unknown format); the core on a temp KAgent folder and fixture
sources (twice is one conversation, a grown session updates and keeps the owner's later messages, a subagent is skipped, a failure
does not stop the rest, the dry run writes nothing, the source tree is unchanged, a locked database); the quote for the model (a
session with an injected instruction, a long one); no `toolCalls` in any stored message; the CLI parse and output; the secrets
redaction. Web: the guide on the real routes against fixture folders.
