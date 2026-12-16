# Spec: import from other agents (v0.0.3, stages M1 and M2)

Plan: `plans/importer.md` (local). Past sessions of Claude Code and ZCode on this machine become KAgent conversations.
Out of scope: skills of other tools, AGENTS.md (steps 2 to 4 of the plan's guide; the Skills page has its own import). The MCP step (M4)
is section 8: it offers the servers at an address (Claude Code) and the servers of ZCode, programs included but off (section 8.1).
Copilot CLI sessions are section 1 (third source); Claude Code's commands as skills are section 9.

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
- **Copilot CLI** (v0.0.3, A-imp-cop; the folder `cwd` of a session is read by `project_of` as an absolute path without `..` or not at all, a link is resolved to the project it leads to; the file is read through `take(1 GiB)` whatever it has grown to; an imported message is marked by `imported.messages` of the meta and given to a model only as the quote of `session/imported.rs`, every line `> `): `~/.copilot/session-state/<id>/events.jsonl` (JSON lines) and `workspace.yaml` beside it (`name`:
  the title, `cwd`: the folder, `created_at`, `updated_at`; read as `key: value` lines, a block scalar gives its first line; nothing is
  interpreted). Format taken from the `import-sessions` skill (from documentation, not recorded). Used: `type` `user.message`
  (`data.content`: a user message) and `assistant.message` (`data.content`: text; `data.toolRequests[]` {name, arguments}: a tool
  call), `timestamp`. The events that carry a tool's RESULT are not documented there and are not read: a call is stored without its
  result. Every other `type` is ignored without being counted as bad. A session is a folder: a folder or an `events.jsonl` that is a
  link, or not a regular file, is skipped with the reason `is a link` or `is not a regular file` (never followed); a file over 1 GiB
  is skipped with `file over 1 GiB`; the line cap (8 MiB) and every limit of section 3 are the others'. The session id is the folder's
  name; its key (for the choice of folders) is the `cwd`. The stamp is size and mtime of `events.jsonl`, so an import again is
  `skipped: unchanged`, or `updated` without doubles (the id is `imp-copilot-<24 hex>`). The source is `copilot`, label `Copilot CLI`.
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

`kagentd import --from claude|zcode|copilot [--since 30d] [--project <path>] [--dry-run] [--create-projects]` (the product's `kagent`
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

## 8. The MCP step: servers at an address (M4, v0.0.3)

Another agent's configuration lists MCP servers. The step finds the ones that are an ADDRESS (`type` `http`, `streamable-http` or `sse`,
or an entry with a `url`) and offers each to the owner through the SAME code as Settings -> MCP servers -> Paste a config
(`mcp-client.md` section 8.4: `paste::entry`, `Pasted::check`, `Mcp::add_checked`). There is no second copy of a rule.

- **Where it looks** (read only, `Sources::home()` so `KAGENT_IMPORT_HOME` replaces the home folder): Claude Code's `~/.claude.json`
  (`mcpServers` of the user, and `projects.<folder>.mcpServers`) and the `.mcp.json` of each folder named in its `projects` (at most 50
  folders; a file over 1 MiB is skipped with a line saying so). Other agents are not read yet; the code takes a list of files, so one
  is added by naming its path and shape. A file that does not parse is reported with its name and the parser's position, never its
  content. An entry that starts a program (`command`) is only counted ("N entries start a program: add them with Paste a config"):
  adding a program is a different decision (its warning is in section 7 of `mcp-client.md`) and this step does not make it.
- **When**: only when the owner presses "Look for MCP servers" (`GET /api/import/mcp`). It reads the files and connects to NOTHING: no
  Test, no lookup of a name, no request. Connecting happens only on the owner's Test of the saved server, or after Confirm (the server
  starts as any added server does).
- **What the owner sees per entry**: where it was found (the agent and the file), the name (the corrected one when the other agent's
  breaks the rule or exists here: `my-server`, `gozd-2`; editable), the address, the header NAMES, the tick "this server is on my
  network" (offered unticked; an address on this machine or a local network cannot be confirmed without it), "ignored: <keys>", and
  this line: "The value of each header will be copied from the other agent's file into KAgent's secret file (mcp.secret). It is not
  shown here." A header value is never shown, in any view, event, log line or error of this step. An address is shown without a
  `user:password@` part and with the VALUES of its query dropped (`?a=...`), because such a part may be a secret.
- **A placeholder** (`${VAR}` or `${VAR:-x}` in a header value): the entry is offered with the variable NAME ("needs a value:
  GOZD_TOKEN") and a field for the value. KAgent expands nothing and does not read the daemon's environment. Confirm stays off until
  every placeholder has a value; the value typed goes to `mcp.secret` like a pasted one and is never sent back.
- **What is refused, and why** (the paste checks, unchanged): not `https` (plain `http` only for a loopback address); a
  `user:password@` part or a `#` part; a query parameter whose name looks like a secret (the secret is in the URL: put it in a header);
  an address that is local without the tick; a header the transport sets itself (`Host`, `Accept`, `Content-Type`...); a name that
  breaks `[a-z][a-z0-9-]{0,19}` (offered corrected); a name that exists (offered `name-2`...). Such an entry shows its reasons and has
  no Confirm.
- **Confirm** (`POST /api/import/mcp` with `confirm: true`), one server at a time: the file is read AGAIN, the entry is found by its
  key, the owner's name, tick and values are applied, the paste checks run again, and the server is added enabled with EVERY tool off.
  The secret values come from the file at that moment, never from the page. Nothing is added before it; there is no "add all".
- **Owner only** (security work): the routes are in the owner's table, so an agent token is 403 there (the walk over the table in
  `agent_api/tests_walk.rs` covers them), and the key `mcp` stays protected for the `settings` tool. A file of another agent is
  untrusted text: its server names, addresses and header names are shown as data and change nothing by themselves.
- **Tests**: fixture folders in a temporary home with invented servers and a fake token that is searched for in every response and
  every log line of a scan, a preview and a confirm; the scan opens no socket (a listener on loopback sees nothing); placeholder, bad
  name, existing name, local address, secret in the query, `sse` and `streamable-http` types, a program entry counted only; a confirm
  puts the value in `mcp.secret` and not in `mcp.json`; two confirms of one key give "exists". Web: `scripts/test-mcp-import-web.py`.

### 8.1 ZCode's servers (A-imp-zmcp)

The step also reads ZCode's files, `Sources::home()` again: `~/.zcode/cli/config.json` (only `mcp.servers`, a map) and
`~/.agents/mcp.json` (only `mcpServers`), at most 8 MiB, a link not followed (shape from ZCode's own tests, from documentation, not
recorded; nothing else of these files is read, kept or shown). The same rules as above hold: nothing is read before the button, nothing
connects, one server per confirm, the file is read again at the confirm. What differs: an entry of ZCode that starts a program
(`command`, `args`, `env`, `cwd`) is OFFERED, not only counted, because the owner asked for it:

- The owner sees the command, the arguments and the NAMES of the variables (never a value), and this line: "This starts a program on
  your computer. It is added OFF. Switch it on in Settings -> MCP servers when you trust it." A value of `env` is read from the file at
  the confirm and goes to `mcp.secret` as a pasted one does; it is in no view, event, log line or error of this step.
- **The card shows everything that would run** (a secret may be masked, a command never). The command, every argument (one row each, the
  boundaries marked, line breaks, control and bidirectional characters made visible) and the working folder are shown. Arguments are
  copied as they are into `mcp.json`. Only the VALUE of a secret flag (`--token=VALUE`; `--token` then `VALUE` as two arguments; the
  names that say key, token, secret, password, auth, credential) and the password of an address (`scheme://user:PASSWORD@host`) is
  masked, and only when it is ONE plain word (letters, digits and `. _ ~ + / = -`). Anything else is shown as it is with a warning that it
  may hold a secret. An argument over 2000 characters is cut with "(N more characters)" and the server CANNOT be approved from the import
  (with the reason); so cannot one with over 100 arguments. The two-argument form is masked wherever a server is shown (`GET /api/mcp`),
  and a masked value joins the redaction set of errors and logs (`mcp_client/args.rs`).
- A variable whose name changes what a program loads or runs (`LD_*`, `DYLD_*`, `GIT_*`, `PYTHON*`, `NODE_*`, `PATH`, `BASH_ENV`, `ENV`,
  `IFS`, `HOME` and the like) is shown with its VALUE and a warning ("changes what the program loads"). It is not refused.
- A confirm adds the server with `enabled: false` (the field `off` of the paste type): no process is started, nothing connects, every
  tool is off. Switching it on is the owner's second step on the MCP page, where the warning of `mcp-client.md` section 7 stands.
- A `${VAR}` in an `env` value is a placeholder like one in a header: the name is shown, a field takes the value.
- The programs of Claude Code's files are still only counted.
- Tests: `import/mcp_zcode_tests.rs` (fixtures from documentation): both files, the program entry offered with command and env names,
  a fake secret searched for in every view, scan and log line, the confirm writes `mcp.secret` and not `mcp.json`, the server is off and
  no process ran, a placeholder, an existing name, a link and a file over the cap skipped with a line.

## 9. Claude Code's commands as skills (A-imp-cmd)

A Claude Code command is a file `commands/**/*.md`: `~/.claude/commands/` (user) and `<folder>/.claude/commands/` for each folder named in
`~/.claude.json` `projects` (at most 50 folders, `Sources::home()`; depth at most 3; at most 200 files; a file over 100 KB, a link or
a folder that is a link is skipped with a line; what the limits leave out is named: "N commands not read", "N project folders not read", "N entries not read"; at most 500 entries are read of one folder). Its name is the path without `.md`, a folder as a prefix with `-`
(`git/commit.md` is `git-commit`), made to fit `[a-z0-9][a-z0-9-]{0,63}`. It is offered, never imported by itself: the owner presses
"Look for commands" in Settings -> Import (`GET /api/import/commands`, which reads files and nothing else) and imports each one he
chooses (`POST /api/import/commands` `{keys: [...]}`; the file is read AGAIN).

- **It becomes a skill** `<config>/skills-imported/<name>/SKILL.md` through the review of imported skills (`skills.md` sections 7 and
  10): the name is added to `skills.disabled` BEFORE the file is written, so it is OFF until the owner switches it on in Settings ->
  Skills; a name that any skill has, or that has a folder or a link in the imported root, is skipped with `name exists`. The copy
  lands in one step (beside the root, then renamed); where it came from is noted as for other imports.
- **Frontmatter**: `description` is kept (else the first non-empty line of the body, cut at 140). `name` is never taken from the file.
  `allowed-tools`, `model`, `argument-hint`, `disable-model-invocation` and any other key have no field in KAgent: they are DROPPED
  and listed on the card with their values (as text). The tool permissions of the file grant NOTHING: the skill runs under the owner's
  permission mode and rules.
- **`!`-lines and `@`-references** (`` !`cmd` `` and a line that starts with `!`; `@path` words): neither is run nor read, at import or
  later. They stay in the body as text; the card lists each (the first 20, each cut at 200 characters), and the body starts with a line
  saying that they were not run and not read, so the model does not take them for results.
- **Arguments**: `$ARGUMENTS` becomes "the request that follows /<name>" (KAgent sends `/<name> <request>`, `skills.md` section 6);
  `$1` to `$9` are not supported: kept as text, named on the card.
- **Redacted, scanned apart**: the text of a file passes `import/redact.rs` before it is in the skill or on the card. The files are read BEFORE the lock of the imported skills is taken, for at most 10 s (a folder on a dead mount blocks nothing else; the answer is a timeout and nothing is imported). Two commands that give one skill name: the first is written and noted, the second is listed as `name exists`.
- **Untrusted**: the text of the file is data. It is shown on the card as text, it is never the owner's own words, a consent or a
  "go". A body over 100 KB is skipped.
- **Owner only**: both routes are in the owner's table (an agent token is 403: the walk of `agent_api/tests_walk.rs`).
- **Tests**: `skills_import/commands_tests.rs` (fixtures from documentation): a file becomes a skill that is off, with the
  description, without `allowed-tools`; `!` and `@` are text and a marker file that a `!`-line would create does not exist; `$ARGUMENTS`
  and `$1`; a name that exists; a link, a huge file and a nested folder; the same file twice is `name exists`; no response or log holds
  a canary. Web: `scripts/test-mcp-import-web.py` (the commands card).
