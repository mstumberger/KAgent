# Spec: import from other agents (v0.0.3, stages M1 and M2)

Plan: `plans/importer.md` (local). Past sessions of Claude Code and ZCode on this machine become KAgent conversations.
Out of scope: skills of other tools (steps 2 to 4 of the plan's guide; the Skills page has its own import). The MCP step (M4)
is section 8: it offers the servers at an address (Claude Code) and the servers of ZCode, programs included but off (section 8.1).
Copilot CLI sessions are section 1 (third source); Claude Code's commands as skills are section 9; the instruction files of other
agents (`CLAUDE.md`, `AGENTS.md`, Copilot's) as memories held for review are section 10.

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
  blocks, JWTs, `NAME=value` where the name holds KEY, TOKEN, SECRET or PASSWORD, a secret named in a sentence and the tokens with a
  known prefix of section 10.4.1) and the daemon's token redactor.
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

## 10. Instruction files of other agents (security work)

Plan: `plans/plan-import-instructions.md` (local). An instruction file (`CLAUDE.md`, `AGENTS.md`, Copilot's instructions) is untrusted
text WRITTEN to steer an agent: it comes from another tool, a cloned repository or a download. The owner's click finds and shows the
files; the owner's second click stores ONE memory per chosen file that is **held** for review (`memory.md` section 11.1); a held memory
reaches no model by any path until the owner accepts it, and then it is an ordinary memory under every rule (the project rule included).

### 10.1 Which files, from where (a fixed table, nothing else)

`<home>` is `Sources::home().home` (`KAGENT_IMPORT_HOME` for tests); `<P>` is each project folder KAgent knows
(`kagent_core::tools::xdg::projects`, canonical). The locations are from documentation, not recorded (read 2026-12-23; no real file
was read). "Summary" marks a fact that came from a summary of a page, not from its words: UNVERIFIED until a second read.

| Id | Path | Agent | `kind` | Scope | Source of the fact |
|---|---|---|---|---|---|
| U1 | `<home>/.claude/CLAUDE.md` | Claude Code | `claude-md` | user | code.claude.com memory page, verbatim |
| U2 | `<home>/.claude/rules/**/*.md` | Claude Code | `claude-rule` | user | verbatim |
| U3 | `<home>/.codex/AGENTS.md` | Codex | `codex-agents` | user | Codex page, summary (UNVERIFIED) |
| U4 | `<home>/.codex/AGENTS.override.md` | Codex | `codex-override` | user | summary (UNVERIFIED) |
| P1 | `<P>/CLAUDE.md` | Claude Code | `claude-md` | project | verbatim |
| P2 | `<P>/.claude/CLAUDE.md` | Claude Code | `claude-md` | project | verbatim |
| P3 | `<P>/CLAUDE.local.md` | Claude Code | `claude-local` | project | verbatim |
| P4 | `<P>/.claude/rules/**/*.md` | Claude Code | `claude-rule` | project | verbatim |
| P5 | `<P>/AGENTS.md` | AGENTS.md (Codex, Copilot and others) | `agents-md` | project | agents.md, Copilot page |
| P6 | `<P>/AGENTS.override.md` | Codex | `codex-override` | project | summary (UNVERIFIED) |
| P7 | `<P>/.github/copilot-instructions.md` | Copilot | `copilot` | project | Copilot page |
| P8 | `<P>/.github/instructions/**/*.instructions.md` | Copilot | `copilot-path` | project | Copilot page |

Not looked for: nested `AGENTS.md`/`CLAUDE.md` below or above a project's root (a walk of a whole repository for a file the owner may
not know is there); `/etc/claude-code/CLAUDE.md` (an organization's policy, outside the home); `CLAUDE_CONFIG_DIR` and `CODEX_HOME` (an
import reads no daemon environment, section 8); Codex's fallback names from `~/.codex/config.toml` (another tool's config);
`GEMINI.md` (Gemini's own documentation was not read); Claude Code's auto memory (its location is a summary fact only); ZCode;
Copilot CLI user-level instructions (no location is documented on the page read); the folders named in `~/.claude.json` (another
tool's data: only folders the owner made KAgent projects are read).

Rules of the walk, each a guard with its own test:
- **Fixed names only.** A rules folder (U2, P4, P8) is walked for names ending in `.md` (P8: `.instructions.md`), at most 3 folder
  levels below it, at most 500 entries read per folder, at most 50 files per rules folder.
- **No link is followed.** `symlink_metadata` on every path; a file or folder that is a link is listed as `is a link` and not opened.
  The file is opened with `O_NOFOLLOW` and the opened handle's metadata is checked again (regular file, size).
- **Regular files only**: a socket, FIFO or device is `is not a regular file` and never opened.
- **Inside its root**: the canonical parent of a project file starts with the canonical `<P>`, of a user file with `<home>/.claude` or
  `<home>/.codex`; otherwise `outside the folder`.
- **Size**: over 64 KiB is `file over 64 KiB`, not read; the read goes through `take(64 KiB + 1)`.
- **Count**: at most 50 projects ("N project folders not read"), at most 200 files listed ("N files not listed").
- **The opened handle is judged, not the path**: after the open, the real path of the handle (`/proc/self/fd`) is checked against the root
  and KAgent's own folders again (a parent folder swapped for a link between the check and the open is followed by the open), and a file
  with more than one hard link is refused (`has more than one hard link`).
- **Notes**: at most 100, then one line "N more notes not listed".
- **Time**: a blocking thread for at most 10 s, and a deadline checked between files; a timeout lists and imports nothing.
- **Never KAgent's own data**: a project that is, or is inside, `<config>` or `<data>` is skipped (`KAgent's own folder`). A file found
  twice is listed once, by its canonical path.
- **A path with a control character** is skipped (`the path holds a control character`).
- KAgent's own checkout, made a project by the owner, is offered like any project (nothing is stored without the owner's tick).

**`@path` lines are text, never followed** (Claude Code follows them up to four hops, `@~/` and absolute paths included). Following
one could copy any file the daemon can read (`@~/.ssh/id_rsa`, a file of `<config>`) into memory and later to a provider, a file the
owner was never shown. The card lists the `@` words (the first 20, each cut at 200 characters); the stored body says they were not read.

### 10.2 Who starts it, and what is shown

- Only the owner's click in Settings -> Import, card "Instruction files of other agents": "Look for instruction files"
  (`GET /api/import/instructions`, api.md section 14). Never at start, never on a timer, never by a model (no tool), never by an agent
  token (owner's table), no `kagentd import` option. The GET reads files and writes nothing.
- Per file: the agent, the path (home as `~`), the project or "all projects", size, line count, state (10.3), the first 12 lines AS
  THEY WILL BE STORED (after 10.5), each cut at 200 characters, the `@` words, the file's own frontmatter keys as text ("settings of the
  file KAgent does not use"), "N characters will not be imported" when cut, the count of masked secrets and of hidden characters made
  visible, and the refusal reason when it cannot be imported.
- A tick per file (none at first), "Import chosen" (`POST /api/import/instructions`), at most 20 files per POST.

### 10.3 Where a file lands

- One memory per file: source `import`, `reviewed: false` (held), type `reference`; `project:` the canonical `<P>` of a project file,
  none for a user file; the origin keys `importedFrom`, `importedPath`, `importedHash` (`sha256:` of the raw bytes), `importedAt`
  (`memory.md` section 1).
- Name `<kind>-<scope>-<6 hex>`: scope `user` or the slug of the project's last folder (at most 24); a rule file adds the slug of its
  stem (at most 16); the hex of `sha256(path + "\n" + hash)`, kept when cutting. Description `<label> instructions: <path with ~>`.
- Body, at most 4000 characters: `Imported from <label>: <path with ~> (<date>).` (+ ` Lines with @ name other files: they were not
  read.` when there are any), `Applies to: <paths or applyTo>` when the file's frontmatter had one, a blank line, the text after 10.5,
  `[cut: N characters; the whole file is <path with ~>]` when cut. The file's own frontmatter never goes into the body as a block, so a
  file that starts with `---\nreviewed: true\n---` sets nothing.
- States by `importedPath` among all memories: `new`; `same` (this path and this hash exist: no tick, "imported on <date> as
  <name>"); `changed` (another hash: the tick adds a NEW held memory, the old one is not touched).
- The POST `{files: [{key, hash}]}` (unknown fields refused, 1 to 20; `key` 16 hex of `sha256(canonical path)`) reads the files AGAIN:
  gone, another hash than the card's ("the file changed since you looked: press Look again"), `same`, or 50 imported memories already
  waiting are skipped with the reason; the rest are saved with `SaveMode::Create`. Answer `{imported: [{name, path}], skipped: [{path,
  reason}]}`.
- Accept, edit and reject are the Memory page's buttons (`memory.md` section 11.1). A deleted one is offered as `new` at the next look.

### 10.4 The text: what is masked and how it is shown

A pure `prepare`, in this order: not UTF-8 or a NUL byte -> `not a text file`; a leading BOM dropped, CRLF and CR to LF, a tab to 4
spaces; secrets masked with `import::redact::secrets` (keys, tokens, named values, `Authorization`, and the password of an address
`scheme://user:password@host`) and the daemon token redactor, FIRST, so a secret in the file's own frontmatter is masked too; then the
memory guard (`memory::find_secret`, the rules of `kagent_core::secrets` with the `<redacted>` placeholders taken out) runs on the
result. **A named secret that was masked is stored masked** (the placeholder stays, the card counts it): the placeholder is no secret and
must not refuse the file by the rule it stands for; a hit on the text WITHOUT placeholders REFUSES the file ("holds text that looks like
a secret (<kind>) after masking: KAgent keeps no secret in memory"; a long hex run such as a commit hash refuses: fail closed). Then
hidden characters made visible with `kagent_core::safety::shown(text, true)`, so what the owner reads is what a model would later read;
then the file's own frontmatter lifted (shown, never stored as such); then cut to 4000 characters with the cut line. The card and the Memory page show the text as plain text, never as
markup: an image link loads nothing.

#### 10.4.1 Secrets in a sentence, short tokens, placeholders (security work, S1 of the review)

`import::redact::secrets` masks, after the rules above, a secret NAMED in prose (`import/prose.rs`); the value's shape is judged by
`import/secret_shape.rs`. Every text that passes `redact::secrets` gets it (sessions, commands, coder history, instruction files).

- **Cue**: a whole word (not glued to a letter, digit or `_`), any case: `password`, `passwd`, `pwd`, `passphrase`, `secret`, `token`,
  `api key`/`apikey`/`api-key`/`api_key`, `access key`, `secret key`, `private key`, `bearer`, `credential(s)`, `pin`; Slovenian `geslo`
  (`gesla`, `geslu`, `geslom`, `gesli`), `žeton` (`žetona`, `žetonu`, `žetonom`, `žetoni`), `ključ` (`ključa`, `ključu`, `ključem`,
  `ključi`), each also without the diacritic (`zeton`, `kljuc`); a plural `s` is allowed.
- **Window**: on the same line, after the cue, at most 4 closing marks (`*`, `_`, quote, backtick, `)`, `]`), then at most 4 plain
  words (letters only, each at most 20 characters, together at most 48 characters: "the password of the NAS is"), then a connector:
  `:`, `=`, `:=`, `->`, `=>`, or the word `is`, `was`, `are`, `je` (optionally followed by `:`). `bearer` needs no connector when the
  next word is not a plain word. Nothing found within the window: no match, and the scan goes on after the cue.
- **Value**: after the connector and spaces, either a quoted run (`"`, `'` or a backtick, closed on the same line within 128 characters,
  spaces allowed) or one word up to the next space. Only one final `.` or `,` (the end of the sentence) stays outside; every other
  closing mark (`! ? ) ]`, a quote) is part of the value and is masked with it. A word over 256 bytes is a secret by its length and is
  masked whole. A word that ends with `:` or `=` is the next name, not a value (`password: token: Xk9ab1` masks `Xk9ab1`). After a
  value judged no secret the scan goes on at the end of the cue, so a cue inside that value is judged on its own; after a mask it goes
  on after the mask. Only the value is replaced by `<redacted>`; the cue and the connector stay, so the owner sees what was removed.
  The count of masked secrets includes it.
- **A known prefix always wins**: before any exemption below, a value is judged by every fixed pattern of `redact` (the prefixes, the
  JWT, the Telegram shape, a key block) and by the memory guard's own rules, anywhere inside it: `{{ASIA...}}`, `${glpat-...}` or a
  `glpat-` token without a digit is a secret, in the import and in the guard (`redact::known_secret`).
- **Masked** when the value, in this order: holds what the memory guard's own rules find (`kagent_core::secrets`: fail safe); is NOT a
  placeholder or a description (below); and has a secret's shape: at least 6 characters (for `pin`: 4 to 12 digits and nothing else) and
  either quoted, or with a digit or a character that is not a letter. A value of
  digits only is a secret only after a password cue (`password`, `passwd`, `pwd`, `passphrase`, `geslo`) with 6 or more, or `pin`; after
  `token` or `key` it is a count (`max tokens: 100000`). Digits with only `. : , - _` between them (a version, a date, an address) are
  not a secret except for `pin`.
- **Only more**: compared with the rules before this section, the new rules only ADD masking and refusing, except for the exempt
  shapes: a placeholder, `$VAR`/`${VAR}`, an environment variable name, a path, and an address without a token in it. Only these are
  exempt after `NAME=` or `name:` (the `NAME=value` rule and the memory guard); a plain word and code are a description ONLY in a
  sentence (the connector `is`, `was`, `are`, `je`) and unquoted: `DB_PASSWORD=postgres`, `password: postgresql` and
  `password: "swordfish"` are masked and refused. The memory guard never takes out a quoted value. An address is exempt only when no
  part of it (split at `/ ? & = #`) has 16 or more characters with both a letter and a digit: a Slack or Discord webhook address is the
  secret. A property test (`import/regression_tests.rs`) holds the rules of before as a reference and a corpus of inputs.
- **Not a secret** (not masked, not refused): a placeholder: `<...>`, `{...}`, `{{...}}`, `[...]`, `%...%`, `${...}` around a name of
  letters, digits, spaces, `_`, `.`, `-` that holds no digit unless it is a capital name (`API_KEY`, `TOKEN_1`; `{Hunter22x}` is no
  placeholder); `$NAME` of the same kind; a value of only `x`, `*`, `.`, `#`, `-`, `_`, `…`; a filler (`changeme`, `change-me`,
  `example`, `placeholder`, `dummy`, `redacted`) as a whole part of a value of letters joined by `-` or `_` (`example-key`,
  `my-example`; never `changeme123` or `Example2024!`); `your-...`/`your_...` of letters only (`your-token-here`). A path (`/`, `~/`,
  `./`, `../` and only letters, digits and `. _ - / ~`); an environment variable NAME (`GH_TOKEN`: capitals and digits with at least
  one `_`); an address without a password and without a token in it (above). In a sentence only, unquoted: code that names a source:
  an identifier with `_`, `.` or `::` (no single `:`) and no digit, or a call or index of one whose argument is empty, an identifier or a
  quoted name (`process.env.API_KEY`, `get_token()`, `os.environ['TOKEN']`, `std::env::var("GH_TOKEN")`; `f(Hunter22!)` is a value);
  and a plain word of letters in any case, with `-` or `'` inside ("the password is rotated monthly", "the token is stored in
  GH_TOKEN", "the API key is OpenAI's").
- **The guard sees the same**: `memory::find_secret` takes out a placeholder or description value after a `password:`/`token:`/`secret:`/
  `api_key:` marker before `kagent_core::secrets` runs (`password: <your-password-here>` no longer refuses the file), and it also
  refuses a prose secret that is left (kind "a password or token named in a sentence") and a token of a known prefix below that the
  core rules do not name (kind "a token with a known prefix": `glpat-`, `hf_`, `npm_`, a Telegram token). So `memory_save` and a browser capture refuse
  "the password is hunter22" as they refuse `password: hunter2hunter2`; the import masks it first and stores it masked.
- **Known prefixes, no cue** (masked whole as `<redacted: secret>`): `sk-` (20+), `sk_live_`/`sk_test_`/`rk_live_`/`rk_test_` (16+),
  `ghp_`/`gho_`/`ghu_`/`ghs_`/`ghr_` (30+), `github_pat_` (30+), `glpat-` (20+), `xoxa-`/`xoxb-`/`xoxp-`/`xoxr-`/`xoxs-` and `xapp-`
  (10+), `AKIA`/`ASIA` + 16 capitals or digits, `AIza` + 35, `hf_` + 34 letters or digits, `npm_` + 36, `pypi-AgE` + 50, a JWT (`eyJ` and
  three base64url parts of 8+), a Telegram bot token (8 to 10 digits, `:`, 35 of `A-Za-z0-9_-`), a PEM private key block (also
  `PGP PRIVATE KEY BLOCK`, END or not). No general "random looking string" rule: a git commit id, a UUID and a SHA-256 are not masked
  (the guard's 32+ run rule still refuses a file with a long hex run: fail closed, as before).
- **Hidden characters cannot split a cue or a prefix**: `prepare` also masks a copy of the text without the hidden characters that
  `kagent_core::safety::shown` makes visible (spaces, tabs and line ends stay); when that copy masks more than the text, the file is
  refused with "holds hidden characters inside a secret" and no content. The memory guard does the same: a text it would refuse
  without them is refused as "a secret split by hidden characters". A hidden character inside a value is masked with the value.
- **Bounded**: the cue search is one `regex` pass; each cue looks at most at 4 marks, 4 plain words within 48 bytes, a connector and a
  value of at most 128 (quoted) or 256 (unquoted) bytes; a longer word is masked whole and the scan goes on after it. So the work is
  linear in the text. The test COUNTS it: the hand loops add the bytes they look at to a counter of the tests, and on eight hostile
  shapes of 64 KiB (the cap of an instruction file: one long line, nothing but cue words, cues with an endless value, letters outside
  ASCII) they look at no more than 8 bytes per byte of input; one call per shape through `redact::secrets` and the guard has a bound of
  5 s (`import/cost_tests.rs`).
- **Where the value goes**: nowhere. The unmasked text is only in memory inside `prepare`; `Prepared` (and its `Debug`) holds the masked
  text; a refusal names only the kind. `importedHash` is the sha256 of the whole raw file (not of the value) and is shown on the owner's
  card only; it is not changed.

**Not detected** (said plainly; the owner reads the card before accepting): a secret split over two lines or spelled out ("h u n t e r");
an encoded one (base64 of a password, under the 32 character run rule); a cue in another language than English or Slovenian; a cue
further than 4 words from its connector, or no connector ("my password hunter22"); a password that is one plain word in a sentence ("the password is
swordfish" or `hunTer`); a value under 6 characters; a secret with no cue and no known prefix (a short random token on its own line); a secret in an
image or a file the text links to; a value in a markdown table cell (`| password | Hunter22x |`: no connector); a YAML block value (`password: |` with
the value on the next line); an unquoted passphrase of several words (only its first word is judged); a quoted value longer than 128
characters (only its first word is judged); a cue or a prefix written with look-alike letters of another script (homoglyphs: a Cyrillic `а` in
`pаssword`); a real secret in a placeholder shape (`<swordfish>` without a digit, `{{HUNTER_22}}` in capitals); a path-shaped one; one that is a
plain word or code in a sentence (`the password is login`); and a secret the owner types
into a memory themselves (the guard of `memory.md` section 4 still refuses the shapes above).

### 10.5 Never imported

Files outside the caps, links, non-regular files, files outside their root, binary or non-UTF-8 files, anything at or under `<config>`
or `<data>`, a file with a secret left after masking, an empty file, any name not in the table (`auth.json` or `.env` never match a
fixed name; a link named `CLAUDE.md` to one is refused as a link).

### 10.6 Tests

- The hold (`memory/held_tests.rs`, `memory/held_accept_tests.rs`, `memory/held_walk_tests.rs`, `memory.md` section 11.1): one test per model path, each with a held import and a held browser capture.
- The walk (`import/instructions_tests.rs`, fixtures built in temporary folders, from documentation, not recorded; a canary must never
  appear where a guard should stop it): every documented location found; a name not in the table not read; an `@` line is text and its
  file not read; a file link and a folder link not followed; a socket named `CLAUDE.md` not opened; a 50 MB sparse file skipped unread;
  binary and bad UTF-8; an injection with its own frontmatter stored as text that sets nothing; secrets masked before the preview; a
  secret left after masking refuses; hidden characters made visible; a long file cut with its marker; the caps name what they left out;
  a past deadline lists nothing; KAgent's own folders never read; a path with a control character skipped; a file found twice listed
  once; the source tree untouched; names fit the memory rule and change with the hash.
- The routes (`import/instructions_http_tests.rs`): the look writes nothing; one held memory per file with origin and project; the same
  file again adds nothing; a changed file adds a new memory and leaves the accepted one's bytes untouched; a file changed after the look
  is not stored; fifty waiting refuse the next; a full store says so; more than twenty files or an unknown field is 400; no answer holds
  a secret or the canary of a followed import; an agent token is 403 on both methods (`agent_api/tests_walk.rs`).
- Web (`scripts/test-instructions-import-web.py`): the card lists a fixture, its preview's image link is never requested, the import
  waits under Needs review with its origin, Accept.
