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
  holding one or a wildcard over one is refused (section 2). An imported file that waits is not refused (decision F6).
- `search_files` leaves out the rows that come from them.
- `list_dir` shows their names and sizes only.

The allow list of commands (`allow-list.md`, U3) never allows a command that reads one of these files or reaches
KAgent's own API, nor one whose path argument resolves into `<config>` or `<data>`; `<config>/allow-list.json` and
`<config>/allow-list-rules-backup.json` are protected files of KAgent's own configuration.

`<data>/net.sqlite` and its `-wal` and `-shm` are protected files too (`network-guard.md` section 5.3, 2026-12-06): the registry of the
router blocks, whose rows the caps count and the unblock trusts. `sqlite3` with a protected file as an operand counts as a change.

Remote access (v0.0.4, `remote.md` section 3.3): the folder `<config>/gateway/` with every file in it, whatever its name (the Gateway key, its TLS keys),
`<config>/gateway-key.json`, `<config>/remote-devices.json`, `<config>/remote-push.secret` and the owner's own `keyFile`, wherever it lies. They are protected files too, and so are his `certFile` and the
unit `kagent-gateway.service` with every drop-in folder that applies to it.

Backups (`backup.md` section 8): the backup folder with every file in it, and any file named `kagent-*.tar.gz`, `kagent-*.gpg` or `kagent-*.partial`, wherever it lies.
`kagentd backup restore` and `kagentd backup --with-keys` are refused as a read is; `kagentd backup` asks in every mode.

Kubernetes (`kubernetes.md` section 8): the folder `~/.kube` with every file in it (sign-in tokens are cached under it), the files of the daemon's
`KUBECONFIG`, every kubeconfig listed in `settings.kube.clusters` (also while Kubernetes is off) and, where k3s is installed, `/etc/rancher/k3s/k3s.yaml`. The
paths are looked up; this list opens none of the files. The redactor of section 3 does open them, and takes only their secret values. So a shell command that names one (`kubectl --kubeconfig ~/.kube/config get pods`) is refused, not asked.
Of a folder of credentials the files in it count, one name further down: a search or a listing in the home folder is not a read of `~/.kube`, a copy of the
whole home folder is. A listed file that lies directly in the home folder or in a project makes a search of that whole folder a read of it: `~/.kube` is its place.

## 2. Commands: refused, never asked (security, the owner's rule of 2026-12-27)

A command that reads a credential or calls KAgent's own API is **refused in every permission mode**, `full` included, from chat, voice,
Telegram, a subagent and an outside agent. There is no card, and no session allowance, Always rule, `allow` override, allow-list entry,
hook or project folder lets it run. Before this it was a card that said "potentially destructive"; the owner allowed such cards by click,
a router password and a part of the token went into a conversation, and a command used the token to answer the API. With the token a
command could approve its own requests, so no card can make it safe.

The rule holds for `shell` (foreground, background, `sudo: true`), `terminal` send and `input` type (the pieces typed before Enter are
read together, `tools.md` section 5). It is decided in the call's assessment (`CallAssessment.refuse`), enforced before any card
(`agent/calls/execute.rs`), by the permission engine (`Deny` before every other step) and once more when the tool runs.
The reason is one plain sentence for the model and the owner: what is refused, why, and what to do instead, for example "refused: this reads
KAgent's own access token; with it a command could approve its own requests. Do not try another way: use the tool for this, or ask the
owner to do it in the app." The code is `agent/hooks/protect/boundary.rs` with `boundary/` (credentials) and `own_api.rs`.

**One list.** The credential files are those of section 1, from `hooks/protect.rs`, for every tool: `read_file`, `read_text`, the project
notes, the restore after a compaction and the commands. Every `<config>/*.secret` is on it, whatever its name, also the agent token of the
`kagent` program (`kagent-agent/token` beside `<config>`), and `providers.json` while a provider key stands in it (no keyring). An entry can be a folder
(`<config>/gateway`): then the folder and any path in it count, also one through a wildcard or with an unknown start.

**What is caught by reading the command** (quotes removed as bash does, `safety/shape.rs`):

- the path as an argument, an option's value (`--file=`, `if=`, `@path`, `file://`, also with a host or `%65` in it), or the target of a
  redirect (`< path`);
- written with `~`, `~user`, `$HOME`, `${HOME%/}`, `$PWD`, `~+`, `KAGENT_HOME` and the XDG variables, `..`, a relative name after a `cd` or `pushd` of the line, from the call's
  `cwd`, through a link that exists, or with quotes or escapes inside the name;
- a wildcard, a `[...]`, a `{a,b}` or a `{a..z}` that covers one, also in the folder of a `cd`; a part of the name that is built at run time
  counts as a wildcard (`<config>/$(...)`), and so does the `{}` of `xargs`;
- a path whose start is not known (`$X/...`, `$(...)/...`, `~other/...`) and whose end is the folder and name of a credential (`kagent/token`);
- a variable or a `for` loop of the same line that holds the path or a part of it;
- inside `$(...)`, backticks, `<(...)`, `bash -c`, `eval`, `xargs`, `find -exec`, a wrapper, and a here-document or text fed to a shell;
- in the text of an interpreter (`python3 -c`, `node -e`, `perl -e`, `awk`, a here-document), also as neighbouring string pieces joined into the path. In code
  the end of the path is enough, whatever stands before it (`os.environ['HOME'] + '/.config/kagent/token'`), and so is the config folder
  by itself, unless a file of another name follows it;
- a program that takes whole folders (`grep`, `cp`, `tar`, `rsync`, `ln`, `mv`...) given the config folder itself;
- a copy, an archive, a move, a link or a mount (`cp -r`, `tar c`, `rsync -a`, `zip -r`, `ln -s`, `mount --bind`, `docker run -v`, `docker cp`) of a
  folder ABOVE it: `~/.config`, `~`, `/`. So an archive of the whole home folder is refused, and the owner makes it in his own terminal;
- `find` from such a folder whose names go to a program that reads (`-exec`, `xargs`, `while read`, `$(find ...)`), unless its `-name` or `-path`
  leaves every credential out, or the program only lists, counts or removes.

Every folder a line goes to counts for every relative name in it, also the one it starts in: from the home folder, `cd /srv/x && tar cf y .` is
refused as well; `tar cf y /srv/x` is not.

A line whose commands stand more than 6 texts deep inside each other is refused too: nobody can read it before it runs.

Not refused: listing names (`ls`, `stat`, `find` without `-exec`), a search with `grep -r` in a folder above the config folder (the redactor
of section 3 stands behind it), a path that is only printed or stands in a commit message, reading
`settings.json`, and a name such as `token` anywhere else. `journalctl` on the daemon still asks, with its true reason: old entries may hold
the start line with the token, and the redactor of section 3 takes it out.

**KAgent's own API** is the port the daemon really has (`protect::own_port`: 7878, or `KAGENT_PORT` under `KAGENT_HOME`) on a loopback address:
`127.0.0.0/8` in dotted, short, decimal, octal or hex form, `localhost` and `*.localhost`, `[::1]`, `0.0.0.0`, the machine's own name, and bash's
`/dev/tcp/`; for `http` and `xh` also `:port` alone. Braces and curl's ranges are written out first (`localhost:{7878,1}`). It counts as an address (`host:port`, or host and port as two arguments), in any program except those that only print or search
text. The digits alone (`grep 7878 x`, `ss -ltn | grep 7878`, a file name) are not a hit.

**The Gateway's ports** (7443, 7444 and the ports now set, `protect/gateway.rs`) lead to the same API and are refused by the same rule. The Gateway listens on an
address of the home network or a VPN, never on loopback, and which one is this machine's changes: so beside the hosts above every private address counts
(`10/8`, `172.16/12`, `192.168/16`, `100.64/10`, link-local, `fc00::/7`), the machine's name with a domain, and the addresses and the name `settings.remote` holds. The cost, taken on purpose: another
machine of the home that answers on one of these ports is refused too.

**A card, not a refusal**: a command that names the program or the unit `kagent-gateway`, whatever it does with it (stop, disable, replace), asks in every mode
through `protect::protected_change`, as a change of one of KAgent's own files does. It reads no secret and calls no API.

**The limit.** A shell cannot be analysed fully. This reading does not see:

- a path or a port computed at run time (`base64 -d`, arithmetic, `dirname` of another file, letters joined in code), or one whose folder and
  name are both unknown (`cat $D/token` with `D` from elsewhere);
- a script file written earlier and run by name, a program of its own, `git add` or an editor's or a build's own rules;
- the folder above taken whole in a way that is not on the list: a search (`grep -r x ~/.config`), a backup program with its folders in a file,
  a container that is started from a compose file, a copy of the home folder made before by someone else;
- a terminal typed step by step: `cd ~/.config/kagent`, Enter, then `cat token`. The pieces of ONE line are read together; the folder an earlier
  line went to is not remembered. The answer of the terminal still passes through the redactor when a tool reads it;
- another name that resolves to loopback, a proxy or a tunnel to it, and a port forward made earlier;
- the coding tools (`coders.md`): they run their own shell, outside this check and outside the redactor's place in `execute_call`.

What the MODEL writes is not covered by the redactor either: the input of a call stands unmasked in the local events of the page and in the
stored assistant message (the audit log and the output are masked). A secret gets there only when the owner typed it or the model had it.

Behind the reading stand: the redactor (section 3), which keeps the value itself out of the
conversation; the file mode 0600, which keeps other users out but not a program of the owner; and the sandbox of a workflow worker
(`workflows.md` section 29), which does not have these files at all. An ordinary shell call has no sandbox: a command that hides what it does
can still USE the token without printing it. Only a separate proof for the owner's routes closes that (section 5).

## 3. No credential reaches the model

- The daemon gives the agent a redactor (`ToolServices.redact`, `kagent_core::redact`). It runs in `execute_call`, before the output is cut to its
  budget and before the result is stored, shown or sent: one place for chat, voice, subagents, tasks and the MCP server. Outputs the agent reads later
  (`task_output`, a session file) pass through the same place. The output file of a background command and the notice of its end pass through it
  too, before they are written.
- **What it knows**: the API token, every secret in the credential files of section 1, the provider keys in memory, and each secret
  KAgent read from or wrote to the keyring. The files are read again when they change. A file or a keyring entry is one value, or a record
  (JSON) of which only the fields that hold a secret count: the name has `token`, `secret`, `key`, `password`, `passwd`, `passphrase`,
  `credential`, `authorization`, `cookie` or `hash` in it, or is `access`, `refresh`, `auth`, `bearer`, `pass` or `pin`; a name that ends in
  `ref`, `type`, `endpoint`, `url`, `uri`, `name` or `id` only speaks about one. The account of a calendar, the scopes and the version of a
  sign-in are ordinary text. In `mcp.secret` every value counts (the owner's variables have any name). Of an address and its secret in one
  entry (`jira.secret`) only the secret counts. Of a PEM file only the private keys count, not
  their first and last lines and not a certificate; the list of the Paired devices holds public keys and counts as no secret. Addresses and file paths are not secrets, nor is a placeholder for a server that needs no key
  (`none`, `ollama`, `lm-studio`...) or a provider key under 8 characters.
- **The rule**: any run of N or more consecutive characters of a known secret is replaced, where N is half the secret's length, at least 6
  and at most 8. A secret of 4 to 5 characters is replaced only where it stands alone; a shorter one is not. The base64 and hex forms of
  a secret count as secrets too. The text put in place is `<redacted: KAgent API token>`, or the name of the other secret.
- A Gateway key (`gk_` and 64 hex characters) is also replaced by its shape, with `<redacted: KAgent Gateway key>`, before the rest: the daemon keeps only
  its hash, and a key that was replaced or revoked is in no file any more.
- Costs, taken on purpose: a word that shares 6 to 8 characters in a row with a password is hidden too, and a piece shorter than N passes.
  Pieces shorter than N taken in many calls, or a copy changed another way (reversed, characters replaced, compressed), are not recognised.
- `kagentd` prints the URL with the token only when stdout is a terminal. Under systemd
  stdout is the journal: there it prints where the token lies instead.

**A kubeconfig** (`redact/kubeconfig.rs`) is mostly ordinary words (`cluster`, `default`, `name`), so only the values of these keys are taken from it, in
its YAML and its JSON form: `token`, `password`, `client-key-data`, `id-token`, `refresh-token`, `access-token`, `client-secret`, `secret` (`_` for `-` too),
from 6 characters on. The same for every other file of the Kubernetes entries. A YAML form it does not read (an alias, an escape inside a quoted value) leaves
the value unknown to the redactor.

## 4. Tests (no root, no network)

- `agent/hooks/protect/tests.rs`: the credential files in every written form (`~`, `$HOME`,
  `..`, `.`), and what is not one (`settings.json`, `token.bak`, `/tmp/token`); shell
  commands that read a credential or call the API (as an argument, quoted, inside `$(...)`,
  in backticks, through a wildcard, after a `cd`, a call to the own port), and those that do not.
- `agent/hooks/protect/boundary_tests.rs`, `boundary_more_tests.rs`: each shape of section 2, and the false alarms that must run.
- `agent/hooks/protect/tests_gateway.rs`: the same for the Gateway's folder, files and ports, and the card for its program and unit.
- `agent/hooks/protect/tests_backup.rs`: the backups, by folder, name and wildcard, and the commands of `kagentd backup` in every mode.
- `tests/refused_credentials.rs`: each shape through the whole call path, with a program that would leave a marker file, in `ask`, `trusted` and
  `full`, with a session allowance, an Always rule, an override and an allow-list entry present: no card, nothing ran.
- `redact/tests.rs`: whole, partial, encoded and short secrets, and text that must stay.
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
  program that holds it can send the same request, with any `Origin`. Signing them by a key of the native window is planned for v0.0.5.

- What the reading of a command does not see and what the redactor does not recognise: sections 2 ("The limit") and 3.
- The token is also in the local storage of the app's browser profiles on disk
  (`<data>/app-profile`, `<data>/widget-profile`, and the Tauri host's `<data>/window-profile`). Reading it there brings it into the
  output, where the redactor takes it out.
- A ticket is a credential for 30 seconds: a process of the owner that reads the browser's command line in that time
  (before the page used it) can exchange it first. The page then shows the refusal, and the owner sees it.
- Journal entries written before this stage still hold the start line with the token;
  `journalctl` on the daemon asks from now on.
