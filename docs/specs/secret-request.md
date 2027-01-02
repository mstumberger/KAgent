# Masked secret request

Status: **parts S1 to S3 are built** (asking, the card's event and routes, the keyring, the list and delete, `secret_run`, the refusal
of commands that read the keyring, the window's card and Settings -> Secrets; tested with a keyring of the tests' own and a mocked daemon
only). Not built: KeePassXC (S4). Section 12 names the parts and section 13 what is open. Security work.

Related: `ocr.md` section 12.10 (the PDF password card, which this generalises), `token-guard.md` (no credential reaches the model),
`config.md` (the secrets table), `remote.md` (what a phone may do), `tools.md`.

## 1. What it is

The agent needs a secret it does not have (a password of a service, an API token for one command). It asks with a tool; the owner types
the value into a masked card in the window; the value goes into the system keyring; the model gets **a reference and nothing else**. Later
a tool can be told to use the reference, and the daemon puts the value where the program reads it. The model never holds the value: not
in a request, a result, an event, the transcript, a log, the audit log or a command line.

## 2. Words

- **secret**: a value the owner typed for the agent's use, kept under a name.
- **reference**: the text `secret:<name>`. It is not a secret and may be in the transcript.
- **card**: the masked field in the window.

## 3. Asking: `secret_request`

`secret_request {name, reason}`:

- `name`: 1 to 40 characters of `a-z 0-9 - _`, chosen by the model; `reason`: one line, at most 200 characters.
- It raises a card and waits, at most 5 minutes. The card shows, as the agent's claim and marked as such: the name and the reason; and
  in the daemon's own fixed words: that the value is kept in the keyring, that the agent will not see it, and that a command which is
  later given it can send it anywhere.
- Result for the model, fixed words only: `stored: secret:<name>`, `not given` (dismissed or timed out), or a refusal. Never the value,
  its length or a hash.
- A name that exists is not overwritten: the card says "replace", and only the owner's answer replaces it.
- **The card's own wait ends the call.** The call's limit is the wait and 30 seconds more (`tool.rs` `limit_ms`), set on the call
  itself, so neither the 15 seconds every tool has by default nor a `timeout_ms` the model names cuts it short.
- **A call that is dropped takes its card down** (a stopped turn, a limit): the card is no longer waited for or listed, and the window
  gets `closed` (`mod.rs` `Card`). A value typed after that is refused with 404 and dropped; it is never answered with 200.
- **A value the owner typed is stored in a task of its own** (`mod.rs` `ask`): a Stop of the turn or the call's limit between his
  click and the keyring's answer does not lose it, and the audit record is written there. The route answers 200 when the card took
  the value, before the keyring has it; when the keyring then refuses, the window gets the event with state `failed` and says so
  (a toast with the name, never the value). The keyring replaces an entry in one step (`secrets/all.rs` `keep`): it never
  deletes first, so an error between two steps cannot lose the old value and the new one. The same `keep` puts keys back at a
  restore. **The stored value is read back** and compared: every agent secret has the same label, and whether every keyring
  (KWallet) replaces by the attributes alone is not known, so an entry that does not hold what was typed ends as `failed`.
  **Storing has 120 seconds**: a keyring that waits to be unlocked does not hold the typed value for ever; after that the
  daemon drops its copy and the state is `failed`. When the keyring was told to store and the read-back then failed, differed
  or ran out of time, **the keyring may hold the new value**: the model hears "not stored: the keyring refused it or did not
  confirm it", and the audit log gets `stored, not confirmed` with the name. The call's own limit is the wait for the owner,
  these 120 seconds and 30 more, so the call is not cut while a store runs. The keyring's label holds the name
  (`KAgent secret for the agent: <name>`), so a keyring that replaced by label could not put one secret over another.
- **One card a conversation, in the daemon.** `secret_request` is a reading tool, so two calls of one answer of the model run
  side by side. While a card of a conversation waits, a second request of that conversation is refused with a fixed sentence
  (also one for the same name, whose card would not say "replace"): what the owner types for one secret can never go under
  another's name. The cards are listed in the order they were asked (`pending`), so a window that connects again shows the same
  card. The window shows one card. The field takes the focus only when the owner is not typing somewhere else. After a card went away
  without his Store or Dismiss (its time ran out, the list was loaded again) no later card takes the focus, however much later
  it comes, until he puts the focus into a card himself or presses Store or Dismiss: he may have been typing a secret, and the
  rest of it must not land under another name. A name that waits is not asked for a second time, in whatever conversation.
- **Two cards are possible, and stay so.** `secret_request` asks no approval by itself. Where the owner made it ask (a tool override
  `ask`, a hook, a project rule), that approval card comes first and the masked card after it: the owner's rule is not skipped. The
  five minutes count from the masked card.

Who can be asked (enforced in the tool, whatever the model was told): only a turn of a top conversation that began as a chat, that the
owner started by typing at the window. Refused with a fixed sentence: a task's turn, a goal turn, a subagent, a worker, a voice call,
Telegram, a mail watch's reader, a turn a paired phone started, an outside agent. **The conversation's origin is not enough**: the
owner can go on in a chat from Telegram, and a captured page, a search from the desktop (KRunner) and a comment on a diff start a
turn in a chat with text he did not write. So both tools keep, for each call, what the agent says when it assesses it
(`Tool::assess_for`: where the words came from, and what started the turn) and run only a call of a turn the owner typed at the
machine (`SecretRequests::owners_own`); a call the agent never assessed is refused. **A typed turn that reads a message the owner
did not type at the machine is no longer such a turn**: a message from Telegram, from a paired phone, by voice, or a comment on a
diff that is queued into the running turn is read at the next request (`agent/mod.rs`), and from then on the turn gets no
secret card and no `secret_run` card (`Agent::took_in`). A card that was already up when the message came stays: nothing is
stored or used until the owner types or clicks at the machine. Known and accepted: a Retry in the window of a turn that
Telegram started counts as typed at the machine, because he pressed it there.

## 4. The card and the value's way

1. The card is an event `secretRequest {sessionId, id, name, reason, replace, state: asked | closed}`. It carries no value, ever.
2. The window posts the value to `POST /api/secret-request/{id}` as raw bytes (not JSON, so no parser can echo it), at most 4096 bytes,
   no NUL. The route answers fixed words. **A paired phone never gets this route**, and the card's event is not sent to a phone.
3. The daemon registers the value with the redactor as it is (no parsing of its shape), stores it in the keyring, overwrites its own
   copy, and only then lets the waiting tool call return.
4. Dismiss: `DELETE /api/secret-request/{id}`.
5. **A card that waits is not lost.** The daemon keeps each waiting card (its event's fields, never a value) and puts them into the
   `hello` frame of the machine's own window as `pendingSecretRequests`; a paired phone's `hello` has an empty list. The window keeps its
   cards outside any view (`web/src/secretCards.ts`): one asked while another view is open, or before the page was loaded again, is
   shown when its conversation is. After a restart of the daemon the list is empty and the window's cards go.

## 5. Where it is kept

The Secret Service keyring, item `app=kagent, kind=agent-secret, id=<name>`. The kind is this feature's own: a reference can never
name a provider key, the Telegram token or any other secret of KAgent.

**No file fallback.** Without a keyring the request is refused with a fixed sentence and nothing is stored. (KAgent's own tokens fall
back to a 0600 file; a value typed for a command does not.)

**An instance with a home of its own uses no keyring.** Under `KAGENT_HOME` (a test, a copy that is tried out) and without
`KAGENT_KEYRING`, no function of `secrets/all.rs` connects to the Secret Service: each goes through `reach`, which checks first. So
such a daemon neither searches, unlocks nor changes the keyring of the login, for this feature and for a backup's keys alike. (Before,
looking up or deleting a name did search it.)

At start every stored value is registered with the redactor again. As built, nothing is kept beside the keyring: the list is the
names of the keyring's items of this kind, without times or the conversation that asked.

## 6. Using a reference: `secret_run`

A tool of its own, not a field of `shell`: `secret_run {command, cwd?, secret_env: {"VAR": "secret:<name>"}}` (1 to 4 entries). It
is its own tool because its card must be asked in every permission mode, `full` too, and allowed at the machine only; both are decided
by the tool's name (`AT_THE_MACHINE_ONLY` in the broker), which `shell` could not carry.

It is a **changing tool** (not read-only, not safe beside another call): refused in the permission mode `read-only` and while a plan
is made (`plan-todo.md` section 2), recorded in the audit log before it runs, and never run in parallel with another call. The
permission engine raises no card of its own for it in the other modes: the tool's own card (rule 3) is the one card.

1. The daemon puts the value into **the environment of that one child process** under `VAR`. Never into the command line, the
   command's text, a file, or the daemon's own environment. **Nothing the command starts outlives the call**: the command runs in
   a process group of its own, and the whole group is killed when the run is over, at its end, at the limit, at a Stop and when
   the call is dropped (`tools/exec.rs` `ends_its_group`). So `cmd &` leaves nothing behind that holds the value. Not reached: a
   child that left the group by itself (`setsid`, bash job control as in `set -m; cmd &`) or that another program runs
   (`systemd-run --user`, `at`); the card's warning that the command can send the value anywhere covers that.
2. `VAR` is `A-Z 0-9 _`. Refused: a name that steers bash, the loader or KAgent (`PATH`, `IFS`, `ENV`, `HOME`, `SHELL`, `PS4`,
   `SHELLOPTS`, `PROMPT_COMMAND`, `USER`, `PWD`, and anything starting `KAGENT`, `LD_`, `BASH`, `DBUS_`, `XDG_`).
3. **Every call raises the tool's own card**, in every permission mode, and nothing remembers the answer. The card shows the command
   and "gets the secret `<name>` as `$VAR`", with the daemon's fixed warning that the command can send the value anywhere. It is
   allowed by a click at the machine only: not by voice, not from a phone (with a Step-up either), not from Telegram. The card holds
   names, never a value.
4. Refused before any card, with fixed words: a turn that is not the owner's at the window (section 3), a reference that does not
   exist or is not of this kind, the text `secret:` in the command, a command as root, a command with hidden characters, and whatever
   `shell` refuses in every mode (reading a credential, KAgent's own API, the keyring).
5. The output has `[secret:<name>]` in place of the value, put there by the tool itself, and is masked by the redactor as all tool
   output is. Each stream is masked by itself before the output is put together, and a piece of
   the value of 4 characters or more at the start or the end of a stream is masked too: a long output is kept from its end, so the cut
   can go through the value (`run.rs` `masked`). A cut inside a character of several bytes leaves the sign of a broken character at that
   end; it counts as part of the piece. A shorter piece at a cut stays. Known limit, stated on the card: the command can send the
   value out or transform it past the mask.
6. Not in the background and not with `sudo`. The command runs at most 120 seconds.

Nothing expands `secret:<name>` inside a command's text, a URL, a header or a file, and `shell` itself takes no reference.

## 7. The owner's list

| Route | Does |
|---|---|
| `GET /api/agent-secrets` | `{secrets: [{name, ref}]}`; never a value |
| `DELETE /api/agent-secrets/{name}` | removes the keyring item and the row; 404 no such name; 503 no keyring answers or none is used (nothing is looked up) |

From a phone: the list passes, delete needs a Step-up. No route and no tool returns a value.

## 8. What never sees the value

The model's request and result, the transcript, every event, `/api/state`, the audit log (the call's record holds the name only; the
tool's fields are named so the audit's field rules do not hash a reference), the daemon log at any level, a command line, the daemon's
environment, a file of KAgent's (the keyring only), a backup without `--with-keys`, Telegram, a phone.

## 9. Limits of this version

- A value under 6 characters is refused: the redactor cannot mask it reliably.
- A command that reads the keyring is refused in every mode, for `shell` and `secret_run` (`protect/keyring.rs`): the keyring's own
  programs (`secret-tool`, `kwallet-query`, ...) and a D-Bus client that names the Secret Service. A program that speaks D-Bus by
  itself (a script in Python, say) is not seen: that door stays open, as it was before this work for all of KAgent's keyring items.
- After a restart a value is masked only once the keyring answered at start.

## 10. Audit

`change` records for stored, replaced, deleted and used; the `toolCall` record of a `secret_run` call holds the command, the variable
names and the references. Never a value.

## 11. Tests

No network, no key, a keyring of the tests' own. The value is in no output, event, argv, file, log line at TRACE, audit line or
session file; it is in the child's environment and only there; every origin but the window chat is refused; a phone cannot post a
value or approve the use; the use always asks and a remembered rule does not skip it; a name of another kind cannot be referenced; no
keyring: refused, no file written; a short value is refused; replace needs the owner. Through the agent, with the daemon's own wait:
a card nobody answers ends by its wait; a dropped call takes its card down and a later value is refused (`tests_cut.rs`). An agent
token and a capture key get no socket ticket, and no socket opens without one (`tests_door.rs`).

## 12. Parts

- **S1** (built): `secret_request` (`kagentd/src/secret_request/tool.rs`), the card's event and routes, the keyring store, the list and
  delete (`secret_request/mod.rs`, `http.rs`), the redactor's raw registration (`redact::note_raw`). Tests: `secret_request/tests.rs`.
  Not tested: the real keyring, the routes over HTTP, a log capture at TRACE, that a phone's socket does not get the card's event.
- **S2** (built): `secret_run` with its card (`secret_request/run.rs`); the guard that refuses direct keyring reads
  (`kagent-core/src/agent/hooks/protect/keyring.rs`). Not tested: the card answered from a phone or by voice (the broker's own tests
  cover the machine-only list by name), a real keyring.
- **S3** (built): the window. The card (`web/src/components/SecretRequests.tsx`) sends the value as plain text (`api.postText`), empties
  the field at once and keeps the value in no state; Settings -> Secrets (`web/src/settings/sections/AgentSecrets.tsx`) lists the
  references and deletes one. Suite: `scripts/test-secret-request-web.py`. Not tested: the card against the real daemon, the approval
  card of `secret_run` in the window (it is the ordinary approval card with the tool's input).
- **S4** (later): KeePassXC as a second place a reference can point into.

## 13. Open

- The PDF password route (`/document-password/{id}`) passes for a phone today; whether to close it is a question of `ocr.md`.
- Only `secret_run` takes a reference: not `shell`, not `web_fetch`, not an MCP server's header.
- No binding of a secret to one program or host: the per-use card is the check.
- The daemon's copy of the value is overwritten when dropped. Four copies are not: the one in the HTTP body, the one the
  keyring library makes, the one in the record that is handed to the keyring (`Kept`, `mod.rs` `item`), and the one read back
  after storing.
- Not tested: the time limit and the Stop of `secret_run` by themselves (the dropped call and the end of the command are).
- A value that is an ordinary word makes the redactor mask that word in every output.
