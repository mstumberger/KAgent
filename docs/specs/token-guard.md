# Spec: token guard (S34)

The agent runs with the owner's privileges. KAgent's own API listens on 127.0.0.1:7878 and
takes the bearer token that lies in `<config>/token`. A file read or a shell command could
bring that token to the agent, and with it the agent could change its own settings and
hooks, or answer its own approval cards (found in S32; read, not tried). This stage closes
the easy ways. It is defence in depth, not a sandbox: an agent that runs code as the owner
can still reach whatever the owner can (section 5).

## 1. Credential files

`<config>/token`, `<config>/router.secret`, `<config>/telegram.secret`,
`<config>/search.secret`, `<config>/calendar.json` (the Google connection: client secret and
refresh token, S45) and `<config>/maps.secret` (the Maps key, S45), `<config>/runs.secret` (the key that signs the pins of the runs, workflows.md section 28.5), `<config>/mcp.secret`, `<config>/mcp-oauth.secret` (the sign-in tokens of MCP servers at an address, `mcp-client.md` section 9.8) and `<config>/agent-tokens.json` (the hashes of the agent tokens, v0.0.3: a hash is not a token, but the list says who may ask). Also, from S36, the login file of the Codex coding tool: `$CODEX_HOME/auth.json`, else `~/.codex/auth.json` (coders.md section 1.3; it is not KAgent's credential, but it holds access tokens and no agent has a reason to read it). Where they are follows `kagentd/src/paths.rs` (`KAGENT_HOME`,
else XDG); the rules read the environment at each check.

- `read_file` refuses them with an error and without a card, in every mode: "refused, the
  file holds a KAgent credential".
- The same check refuses a page captured from the browser that waits for the owner's review (a file under `<config>/memory/` with
  `source: capture` and not `reviewed: true`, `memory.md` section 11.1): `read_file` says "the file is a page captured from the browser
  that waits for the owner's review", the search leaves out its rows, and a shell command that names it, a folder of the memory folder
  holding one or a wildcard over one asks (section 2). An imported file that waits is not refused (decision F6).
- `search_files` leaves out the rows that come from them.
- `list_dir` shows their names and sizes only.

The allow list of commands (`allow-list.md`, U3) never allows a command that reads one of these files or reaches
KAgent's own API, nor one whose path argument resolves into `<config>` or `<data>`; `<config>/allow-list.json` and
`<config>/allow-list-rules-backup.json` are protected files of KAgent's own configuration.

`<data>/net.sqlite` and its `-wal` and `-shm` are protected files too (`network-guard.md` section 5.3, 2026-12-06): the registry of the
router blocks, whose rows the caps count and the unblock trusts. `sqlite3` with a protected file as an operand counts as a change.

## 2. Shell rules (each asks in every mode)

A shell command is marked destructive (the engine's gate that asks in `full` too, as
hooks.md section 5 does; never rememberable) when:

- a word of it names a credential file in any written form: as an argument, inside `$(...)`
  or backticks, after a `cd` of the line, or through a wildcard before it (`tok*`); `~`,
  `$HOME` and `${HOME}` are read. A listing of the config folder with a wildcard
  (`ls ~/.config/kagent/*`) is caught too: that is the safe direction;
- it runs `journalctl` on the daemon (the command names `kagent`): the journal may hold the
  start line with the token;
- it contains `7878`, the port of KAgent's own API.

## 3. The token never reaches the model

- The daemon gives the agent a redactor (`ToolServices.redact`) that replaces its token in
  every tool output with `<redacted: KAgent API token>`. It runs in `execute_call`, after
  the output budget and before the result is stored, shown or sent: one place for chat,
  voice, subagents, tasks and the MCP server. Outputs the agent reads later (`task_output`,
  a session file) pass through the same place.
- `kagentd` prints the URL with the token only when stdout is a terminal. Under systemd
  stdout is the journal: there it prints where the token lies instead.

## 4. Tests (no root, no network)

- `agent/hooks/protect/tests.rs`: the credential files in every written form (`~`, `$HOME`,
  `..`, `.`), and what is not one (`settings.json`, `token.bak`, `/tmp/token`); shell
  commands that read a credential or call the API (as an argument, quoted, inside `$(...)`,
  in backticks, through a wildcard, after a `cd`, `journalctl` on the daemon, a call to
  port 7878), and those that do not.
- `tools/shell.rs`: such a command asks in every mode (`destructive`, not read-only);
  reading the settings stays read-only.
- `tools/files.rs`: `read_file` refuses a credential file and does not leak its content
  (with an injected check and a temporary file, never the owner's token); the rows of
  `search_files` from a credential file are recognised.
- `tests/token_guard.rs`: a tool output that holds the token reaches the model and the
  session without it; without a redactor it passes unchanged.

The calendar module adds one rule of its own (`calendar.md` sections 1 and 5): a token or a key
never appears in a tool result, a view, an error or a log line. The access token lives in memory
only; Google's own error text is scrubbed of the key and the token before it is shown; the Maps
key travels in a header, never in a URL. `calendar/tests/secrets.rs` runs a whole session against
the fake Google with the log captured and greps all of it.

## 4.1 The token on no command line (2026-11-30)

The daemon started its window with the token in the address of the browser's command line, which every process of
the owner can read (`ps`, `/proc/<pid>/cmdline`). Now no program KAgent starts carries the token in an argument: a
window opens with a one-time ticket (30 s, one use, loopback only) that the page exchanges for the token once
(`shell.md` section 10.4); shell launchers send the bearer header on standard input. A `#token=` address is refused by
the page. Tests: `appwin/ticket.rs`, `appwin/tests.rs` (the command lines), `scripts/test-launchers.sh`.

The Tauri host (`kagent-window`, `shell.md` section 10.11, 2026-12-15) gets the address with the ticket as the first line of its
standard input: its command line is its path alone (in the window's scope), its environment is the daemon's, which holds neither the
token nor a ticket, and its error lines never quote a line it was sent. Test: `appwin/tauri_host_tests.rs` (a stand-in host reads its
own `/proc/<pid>/cmdline` and `environ` and finds neither the ticket nor any 64-hex secret; the ticket on its standard input opens the
window once).

## 4.2 The sockets open with a one-time ticket (2026-12-16, A-ws)

The two WebSockets, `/ws` (the window's events) and `/live` (live and pipeline voice), took the long-lived token in the
query string (`/ws?token=`, `/live?token=&session=`): an address ends up in histories, in anything that logs addresses and
in devtools. Now the token is in no address of any socket.

- **The ticket**: `POST /api/socket-ticket {socket: "events"|"live", session?: "<id>"}` with the owner's bearer header (an
  ordinary `/api` route, so an agent token or a capture key is refused there) answers `{ticket, expiresInSecs: 30}`: 64 hex
  characters from the system's randomness, good for **30 seconds** and **one use**, kept in memory only, at most 32 at a time
  (a 33rd drops the oldest). `crates/kagentd/src/socket_ticket.rs`.
- **Bound to what it was made for**: a ticket opens only the socket it was asked for, and a `live` ticket only the session it
  named (none named: a new voice session, so `/live` without `session`). A ticket shown on the other socket, or with another
  session, is refused and used up. A body with another key, or another `socket`, is 400.
- **The socket**: `/ws?ticket=<t>`, `/live?ticket=<t>&session=<id>`. A missing, malformed, unknown, used, expired or
  otherwise bound ticket answers 401 before the upgrade. A ticket that matches is used up by that one request; a wrong value
  uses up nothing else. Every compare is in constant time (`server::token_eq`).
- **Why a ticket and not `Sec-WebSocket-Protocol`**: a browser's WebSocket can set no header but the subprotocol list.
  Putting the token there keeps the long-lived secret on every upgrade, in a header the server must echo back in its answer,
  that devtools and any proxy show, and that the daemon's own code would have to keep out of every log of headers. A ticket in
  the address is worth nothing once used or 30 seconds later, and the long-lived token then travels only in `Authorization`
  headers, which are never part of an address. Same pattern as the window's ticket (`shell.md` section 10.4).
- **Origin**: a browser sends no preflight for a WebSocket, and a page of any site may open one to `127.0.0.1` (the Host check
  stops DNS rebinding, not a foreign page that names 127.0.0.1 itself). Before this change neither socket looked at `Origin`; the
  token was the only door. Now both accept a request with no `Origin` (a program: the test suites) or the daemon's own
  (`http://127.0.0.1:<port>`, `http://localhost:<port>`). Any other (another site, another local port, `null`, an extension's
  origin) is 403 before the ticket is looked at, and uses no ticket up. `pnpm dev`'s proxy sends the daemon's own `Origin` on
  the two sockets (`web/vite.config.ts`), as it already sends the daemon's Host.
- **An old page**: a page loaded before the update still opens `?token=`. When there is no ticket, the daemon accepts that
  socket only to say why, and closes it at once with code 4001: `/ws` sends a `notice` of level `error`, `/live` a `status`
  `error`, with "This page is older than KAgent and connects the old way. Reload it (Ctrl+R) to connect again." The token in the
  address is not compared (it gives no answer about the token) and not logged; the daemon logs "a socket came with the token in
  its address (an old page): told to reload". The Origin rule applies first. After the reload the page uses tickets.
- **Reconnect**: the page asks a new ticket for every connection. After a network break or a daemon restart it tries again with
  the backoff it had (1 s doubling to 15 s), the ticket request included, so the owner does nothing. A refused ticket is the same:
  the next try asks a new one.
- **Never logged**: neither a ticket nor the token is written to a log line; a refusal logs its reason without the value.
- Tests: `socket_ticket.rs` and its tests (once, expiry, binding to the socket and the session, guessed, replayed, malformed,
  the bound of 32, the gate with foreign origins on both sockets and the old page), `scripts/test-live.py` and `test-pipeline.py`
  (a real test daemon: a ticket per connection, a replayed ticket and a foreign origin refused, the token in no address, no log
  line and not in the daemon's command line or environment), `crates/kagentd/tests/no_token_address.rs` (no file opens a socket
  with `token=` in its address), the web suites (the addresses the page opens carry a ticket and never the token).

## 4.3 Where secrets are compared in constant time

`server::token_eq` (no early exit; lengths are compared first, which tells only the length, fixed for every secret here) is used by:
the owner's bearer check (`server::bearer_auth`), the window ticket (`appwin/ticket.rs`), the socket ticket (`socket_ticket.rs`),
the agent tokens and run tokens (`agent_api/tokens.rs`, `run_tokens.rs`: the SHA-256 of the value against every record), the
capture keys and the extension's pairing code (`capture/keys.rs`), the login marker (`listen_start.rs`), and the Telegram pairing
code (`bots/settings.rs`, moved to it with A-flood; it was `==`). The calendar's OAuth `state` is a lookup in a map of one-time
random values from a loopback peer, not a compare; left as it is.

## 5. Known limits

- The owner's actions on the page (an approval, logging the day to Jira, `time-tracker.md` section 13) are proved by the token only: a
  program that holds it can send the same request, with any `Origin`. Signing them by a key of the native window is planned for v0.0.4.

- A copy of the token that a command transforms before the output (`journalctl ... | sed
  's/0/x/g'`, `base64`) is not recognised by the redactor.
- A script that reads the token and calls the API without naming the path or the port in
  its command line (a computed port, a path built from parts) is not caught by the shell
  rules.
- The token is also in the local storage of the app's browser profiles on disk
  (`<data>/app-profile`, `<data>/widget-profile`, and the Tauri host's `<data>/window-profile`). Reading it there brings it into the
  output, where the redactor takes it out; an encoded copy is not covered.
- A ticket is a credential for 30 seconds: a process of the owner that reads the browser's command line in that time
  (before the page used it) can exchange it first. The page then shows the refusal, and the owner sees it.
- Journal entries written before this stage still hold the start line with the token;
  `journalctl` on the daemon asks from now on.
