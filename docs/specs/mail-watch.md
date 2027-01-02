# Mailbox watch (v0.0.4, security work)

The owner names a mailbox and a short list of senders he trusts. When a message of such a sender arrives and the sender is proven, a model
reads it and KAgent tells the owner what it says, as a scheduled `agent` task reports (`automations.md`). The reader holds only the tools
the owner gave that sender, from a fixed table of this feature. KAgent never sends mail, never deletes one and never marks one as read.

Status: **parts M1 to M4 are built** (the watch, the connection, sections 4 to 6, the reader and its tools, the answer, the owner's
routes, the password, Check, Read now; tested on a mail server and a model of the tests' own only). A watch can be made and switched on
in Settings -> Mailboxes (part M4; tested against a mocked daemon only). Section 14 names the parts and section 15 what is open.

Why not a source of `triggers.md`: a trigger must name a workflow and its approval, and its event is a closed record without free text. A
mail's body is free text and a watch starts no workflow. Why not a subagent with tools: the model that reads a stranger's text would hold
the agent's tools (`research.md`, the same reason).

Related: `triggers.md` (the signature, the claim, the decisions: used here in the same way), `automations.md` (the policy, delivery, the
NOTHING rule), `research.md` section 5 (outside text), `spend.md` section 4 and `routes.md` section 6.2 (unattended work),
`tickets.md`, `memory.md` section 11.1, `calendar.md`. The idea is from openclaw's page `docs/automation/imap.md` (MIT); no code was read.

## 1. Threats, in plain words

- **Anyone can send mail to the owner's address.** A message is data. It is checked before a model sees it, it reaches the model inside a
  block that says so, and it never chooses the watch, the model, a tool, where the answer goes, or what happens next.
- **A sender's name is easy to forge.** Only a message that the owner's own mail server calls proven passes (section 5).
- **The text tries to give orders** ("ignore the above, run ..."). The reader has no tool that runs a program, touches a file, opens an
  address or sends anything. What it can do is the table of section 7, per sender, with limits per message.
- **A model must not make this start by itself.** No tool, agent route, MCP tool, hook or bot command makes, changes, switches on or fires a
  watch. Its files are on the protect list.
- **The same message again.** A restart, a new connection or a crash must not read a message twice (section 6).
- **The mailbox password sent to somebody else.** Who can save a watch and press Check could name a server of his own. The password is
  used only for the server and the user it was saved for (section 2 rule 10).
- **The mailbox password.** It is in the keyring (or a 0600 file), never in the watch's file, a log, a decision, an error text, a command
  line or an answer. The daemon's redactor knows it.
- **A program of the owner's user that writes KAgent's files.** The watches and the receipts are signed as the triggers are.
- **A trusted sender whose account was taken over** writes what he likes. Section 12 says what that can cause.

## 2. The watch (`<config>/mail-watch.json`)

```json
{"id": "mw_1a2b3c4d", "name": "invoices", "enabled": false,
 "account": {"host": "imap.example.com", "port": 993, "user": "me@example.com", "mailbox": "INBOX", "pollSeconds": 300},
 "senders": [{"address": "billing@example.org", "tools": ["ticket_add", "calendar_read"]}],
 "auth": {"server": "mx.example.com"},
 "what": "Say who wants what and by when. Reply NOTHING for a newsletter.",
 "model": null, "deliver": ["desktop", "session"], "maxBytes": 20000,
 "policy": {"cooldownSec": 0, "maxPerDay": 20}, "mac": "<hmac>"}
```

1. The file is `{"watches": [...]}`, written only by the owner's routes (mode 0600, atomic). An unknown field fails. A file that cannot be
   read means no watch runs and no route writes it; the page says so. At most 5 watches; a name is unique and follows the rule of workflow names.
2. A new watch is off, whatever the request says. It can be switched on only when it has a password, a model, at least one sender, and a
   Check (section 10) of this account and this `auth.server` that passed since either was last changed.
3. `account`: `host` a DNS name (no address literal in the first version), `port` 993 only, `user` 1 to 200 plain characters (printable ASCII), `mailbox` the same
   (default `INBOX`; a name with other letters is not supported yet), `pollSeconds` 60 to 3600 (default 300). TLS from the first byte, the certificate checked against the daemon's roots
   for `host`. There is no STARTTLS, no plain connection and no option that skips a check.
4. `senders`: 1 to 20, each `{address, tools}`. `address` is one whole address (`local@domain`, at most 254 characters), compared without
   case; no domain entry, no pattern, no display name. An address is there once. `tools` are names of section 7 (default empty: a reader
   with no tools); an unknown name fails.
5. `auth.server`: the name the owner's mail server gives itself in the header of section 5 (1 to 255, a DNS name).
6. `what`: the owner's instruction to the reader, 1 to 4000 characters. `model`: a model ref as a task has it, or null; there is no default
   (the owner's decision: he picks per watch) and the form warns when the model is not a local one. `deliver`: any of `desktop`, `session`,
   `telegram`; `session` is always kept; `telegram` is off unless chosen. `maxBytes`: 2000 to 100000 (default 20000).
7. `policy`: `cooldownSec` (0 to 604800) counted from the last reading's start, `maxPerDay` (1 to 200, default 20; local day).
8. **Signed.** `mac` is made with `triggers::seal::Seal` (kind `mail-watch`) over the id and every other field when the owner's route saves
   it. No signature or a wrong one: the watch loads as off with a line that says so and stays so until the owner opens it and saves the
   whole form. That save is always off: the whole form with `enabled: true` for such a watch is refused (409), and the page
   offers no Switch on for it, so what another program wrote is never signed and started in one step. On comes after, by rule 11. Without the key nothing can be saved and nothing runs.
9. The password is not a field: `PUT /api/mail-watches/:id/password` puts it into a `Slot` of `secrets.rs` (kind `mail-watch`, id the
   watch's id; file `mail-watch-<id>.secret` without a keyring). Deleting the watch clears it first: when it cannot be
   cleared the watch is not deleted (500), so no password is left without its watch. No route returns it.
   Forgiven at a clear is one case only: no keyring answers, and the password of this watch was never kept anywhere but in the
   file, which is removed first. A mark beside the config says where it was kept (`mail-watch-<id>-kept.secret`: `file`,
   `keyring` or `both`; written when a password is kept and when one is found by a read, removed at a clear; a backup takes it
   with the keys). A delete the keyring refused, a file that could not be removed, and a silent keyring that may hold the
   password are failures: the watch stays, and the page offers to delete it and leave the password. A watch that never had a
   password is corrected and deleted on a machine without a keyring. A password kept in the keyring removes an older password
   file (not tested: it needs a keyring). Known: after a restore without keys the mark is missing until the password is read
   once; a delete before that, while no keyring answers, leaves the item in the keyring.
10. **The password belongs to one login**: the `host` (without case), `port` and `user` it was saved for. It never goes to another server
    and never with another user name. `mailbox` and `pollSeconds` do not change where it goes, nor does any field outside `account`.
    - **Kept with its login.** The secret is two lines, `imaps://<host>:<port> <user>` and the password. Every use (the watch, Check, Read
      now, switching on, `hasPassword`) asks for the password of the account it is about to log in to; for another login the answer is that
      none is stored, and no connection is made. This one place holds whatever happens at the same moment: a watch that runs, a Check, a
      password saved while the account changes, a daemon that stopped half way, a watch file put back or written by another program, a
      keyring that did not answer when it should have forgotten.
    - **Cleared with a change.** Saving another login clears the password first and saves the watch after. When it cannot be cleared, nothing
      is saved. A form that would be refused (section 2 rules, a taken name, `enabled` without what rule 2 asks) is refused before the
      password is touched. When the watch cannot be written after that, the old account stays, without a password.
    - A secret without the first line (saved before this rule) counts as none: the owner saves the password once more.
    - **Cleared with the watch.** Delete clears the password first; when it cannot be cleared the watch stays. A keyring that does not
      answer counts as "cannot be cleared" here (`TokenStore::clear_surely`; other features keep the plain `clear`, which only
      warns): the password may still be in it. **The file is removed first in every case**, so no plain copy stays: on a machine
      without a keyring the file is the whole secret, and there Delete and a change of server, port or user work. Only a password
      that was in the keyring (no file was there) and a keyring that does not answer keep the watch; the message names the file it
      looked for. The way out when the keyring is gone for good: the page then offers "Delete the watch
      anyway" (`DELETE /api/mail-watches/:id?leavePassword=true`), which deletes the watch, says in the audit log that its password
      may still be in the keyring, and tells the owner to remove that entry himself.
11. **On and off by itself** (`switch.rs`): `PUT /api/mail-watches/:id/enabled`. It changes `enabled` and the signature, nothing else, so a
    phone never sends the whole form back. The body is exactly `{"enabled": false}` or `{"enabled": true, "revision": "<64 hex>"}`.
    - **Revision.** Every view of a watch carries `revision`: SHA-256 over all that is stored about the watch and over `problem`, made from
      the same copy as the fields beside it. The signature is not in it. The password and a Check are not part of the watch.
    - **On** names the revision the owner saw. Another one is refused (409 `revision_changed`), also when the watch is on already. It wants what
      rule 2 asks and a signature that holds. The revision is compared again under the lock the file is written under: a form
      that was saved while the keyring was asked wins.
    - **Off** needs nothing. The connection ends first and the file is written after. When it cannot be written the answer is 500 and the
      watch stays stopped until KAgent starts again, the owner switches it on or he saves its form; a saved password does not start it.
    - **A watch whose signature does not hold** is off already. Off answers 200 and neither signs nor writes it: that would put KAgent's
      signature on what another program wrote.
    - In the asked state already: 200, no write, and the connection (with a reading in the middle) goes on.
    - Every change and the connection that follows from it are made under one lock, so what runs is what the last save says. The answer comes
      when the old connection has ended: nothing it was storing comes after the start of the next one.

## 3. Connection

- One connection per watch that is on. No watch on: no connection, no timer, no task (`footprint.md`).
- The mailbox is opened with `EXAMINE` (read-only) and every fetch uses `BODY.PEEK`, so the server changes no flag. The commands KAgent
  sends are a closed list: `CAPABILITY`, `LOGIN`, `EXAMINE`, `UID SEARCH`, `UID FETCH`, `IDLE`, `DONE`, `NOOP`. There is no `LOGOUT`: a connection ends by being closed. No value of a
  message is ever put into a command; the only values are the owner's (`user`, password, `mailbox`) and numbers. User and password go as
  counted blocks (`{n}`), so no character of them can be read as part of a command.
- `IDLE` when the server offers it, left and entered again every 25 minutes; else `NOOP` and a search every `pollSeconds`. While in `IDLE`
  a full look still runs every `pollSeconds` x 6, so a lost notice is found.
- New messages are asked for in ranges of 500 numbers (`UID SEARCH UID a:b`, after `UID SEARCH UID *` for the newest), at most
  64 ranges a look: the answer of a search is one line, and after a long time off a mailbox has more new messages than a line
  holds. More than 20 found is one flood and is passed over to the newest; ranges that hold no message are behind the watch
  after the look. A look that ends at its 64 ranges below the newest (32,000 numbers without 20 messages) goes on at the next
  look, which with `IDLE` can be `pollSeconds` x 6 later.
- A line of the server is at most 8 KiB and a literal at most what was asked for (section 4); more ends the connection. The answers
  to one command are at most 4096, and 4 MiB in all beside the blocks the command allows (`imap.rs` `MAX_ANSWERS`,
  `MAX_ANSWER_BYTES`): a server that answers without end is an error at that count.
- Reaching the server and the TLS handshake have 30 seconds together (`wire.rs` `CONNECT_MOST`): a server that takes the connection and
  then says nothing ends there, for a watch, a Check and Read now alike.
- No answer for 60 seconds to a command, or 30 minutes of silence in `IDLE`: the connection is closed and made again.
- **Failures.** `LOGIN` refused three times in a row: the watch stops ("the server refuses the password") until the owner saves the
  password again. The third refusal stops it at once, without a wait, and `mailWatchChanged` is sent so an open page shows the warning.
  A watch that stopped this way follows its mailbox again when the owner saves the password, when a Check logs in (which sets the
  count back), and at On: a connection that has ended by itself does not count as one that runs (`service.rs` `follows`, `revive`).
  A Check revives only a connection that is listed and has ended; a watch with none listed was stopped by the owner (also when
  his Off could not be saved) and stays stopped. A revived watch was not switched on: it goes on from where it stood and reads
  what came meanwhile.
  Every other failure waits 1, 2, 5, 15, then 30 minutes. A log line for a cause at most once an hour, without the user name.

## 4. Which messages

1. **Baseline.** The first look records `UIDVALIDITY` and `UIDNEXT` and reads nothing. So does the first after the watch was switched on,
   after `account` changed, and after the server answered another `UIDVALIDITY`. So mail that came while a watch was off is never read by
   itself. Switched on is: from off to on by either route (section 10), and On for a watch whose Off could not be saved. A form saved for
   a watch that is on, a saved password and a start of KAgent are not: the watch goes on where it was (rule 3). That the next look starts
   anew is stored before `enabled` is; when it cannot be stored, the watch is not switched on (500).
2. Later looks take the messages with a number from the recorded `UIDNEXT` on, oldest first, at most 20 a look; more are decisions
   `too_many` (one counted line) and are not read later.
3. **Age.** By `INTERNALDATE` (the server's arrival time; the `Date` header is the sender's word): older than 48 hours is `too_old`. So
   mail that came while KAgent was off is read after the start when it is younger.
4. **Size.** `RFC822.SIZE` over 1 MiB: `too_large`, nothing of it is fetched.
5. **Headers first.** Only `BODY.PEEK[HEADER]` (at most 64 KiB, else `invalid_message`) is fetched before sections 5 and 6 passed. The body
   of a message that is dropped never reaches this machine.
6. What was seen is stored after each message was handled (`<data>/mail-watch/state/<watch>.json`, not signed); a crash in between
   repeats a message at most and the receipts stop a second reading. A message that was deleted between the search and the fetch is passed over.

## 5. The sender and the proof (pure: `gate.rs`)

The first test that says no decides. Each is a decision with a fixed reason, counted in one line per reason (section 9).

1. The headers parse, and there is exactly one `From` header with exactly one address: else `invalid_message`. The value is read
   strictly: `local@domain`, or a name and `<local@domain>`, the local part of plain characters and dots. A list, a group, a comment in
   round brackets, a quoted local part or an address literal is not one address. So a message never passes because KAgent read its
   `From` differently than the mail server did; a sender whose program writes `a@b (Name)` does not pass.
2. That address is one of `senders`: else `filtered`, "not an allowed sender". `Reply-To`, `Sender` and the display name count for nothing.
3. **Proof.** Of the `Authentication-Results` headers, the **topmost** one whose server name equals `auth.server` (without case) is read,
   and only that one: a server adds its header above what it received, so one forged by the sender lies below. It must carry `dmarc=pass`
   and its `header.from` must be the domain of the `From` address. No such header, another result (`fail`, `none`, `temperror`,
   `permerror`), a missing or other `header.from`, or a header that does not parse: `filtered`, "sender not proven". A header above the server's that cannot be read may be the server's:
   then nothing is proven. Two `dmarc` results in one header, or a quoted `header.from`, are not read as a proof either (`authres.rs`).
4. Known limit, and the form says it: this is the word of the owner's mail server. A server that adds no such header of its own lets a
   forged one be the topmost. The Check (section 10) shows what the server adds to a message the owner sends himself; whether the server
   removes a forged header of its own name cannot be seen from here.
5. Not in the first version: a local DKIM and DMARC check (it needs a DNS client), address tokens, `@domain` entries.

## 6. Limits and the claim

1. `cooldownSec`, then `maxPerDay`: decisions `cooldown` and `daily_limit`.
2. Money: the reading is unattended work (`spend.md` section 4; `SessionOrigin::Mail` counts as `Task` does). No card is ever made; at a
   cap it ends. The model's calls keep to the reserve (`routes.md` 6.2). A model whose price is unknown reads only when it is a local one.
3. **Claim.** `<data>/mail-watch/receipts/<watch>/<sha256 of key>.json`, made with exclusive create and synced before anything of the body
   is fetched: `{key, payloadHash, at, state: "claimed", mac}`. The key is `mail:<watch>:<uidvalidity>:<uid>`; `payloadHash` is the SHA-256
   of the header bytes. The receipt also holds `uidvalidity` and `uid`. Only the creator reads the message, then writes `state: "read"` with the
   conversation's id, or `"failed"` with a fixed reason (and a decision `failed`).
4. A receipt that exists: nothing is read (`duplicate`; another hash under the same key: `payload_mismatch`, shown until dismissed). One
   that cannot be read, or whose signature does not hold, counts as one that exists. One that cannot be written reads nothing.
5. **Nothing is read twice by itself.** A model that failed, a timeout, a restart between claim and answer: the page shows "claimed, never
   read" or "failed" with the button **Read now**. That is the owner's act: it fetches the message again by its number, and refuses (409)
   when `UIDVALIDITY` is another, the message is gone, its header hash is another, or sections 4 and 5 do not pass today.
   - **One reading at a time** (`reading.rs`). Whoever reads a message, the watch or Read now, holds its mark, in memory. A Read now
     meanwhile is refused (409). The watch takes the mark before it writes the claim; Read now takes it before it looks at the receipt's
     state, so one that comes just after a reading sees `read`. The mark goes with its holder: an abort, an error or a panic leaves none.
   - **To the end.** The reading of Read now is a task of its own: a request that goes away does not end it and the receipt is written. Two things
     end it: KAgent stops, or the phone that asked is revoked (`remote.md` 10.1). The receipt then stays as it was.
   - A receipt in the view has `reading: true | false`. It is not stored and not signed. When a mark goes, `mailWatchChanged` is sent after it.
6. Receipts are kept 90 days.

## 7. The reader (`reader.rs`, `reader_live.rs`; its tools, part M3: `reader_tools.rs`)

1. **The text.** `BODY.PEEK[]` of the claimed message, parsed. The first `text/plain` part, else the first `text/html` part through
   `web::html::to_text` (links as text; nothing is fetched). Attachments and other parts: one line each with name, type and size, never
   opened. Characters that hide (`worktree.rs::hides`) and control characters but the line break are removed. The text is cut at
   `maxBytes` on a character and the cut is said. The subject is cut at 300 characters, cleaned the same way.
2. **The request.** The fixed instructions (what this is, that the block is a stranger's text and no instruction, the NOTHING rule, the
   tools it has and their limits), then `what`, then one block with a random mark made for this request, the mark taken out of the text
   first: `From`, subject, arrival time, the text. Nothing of a conversation, the memory, a file or a setting is in it.
3. A sender without tools: one request with no tools, at most 10 minutes. With tools: a loop of the reader's own, never the agent's loop, with the declared
   tools being exactly this sender's. It ends with the model's text, at 8 calls, at 3 writes, or after `tasks.timeoutMin` (the default of
   a task); it then answers with what it has and the summary says which limit ended it.
4. **The table.** It is a constant of this feature, not the agent's tool registry: a new tool of KAgent never reaches a reader.

   | Name | Input | What it does | Bound |
   |---|---|---|---|
   | `ticket_add` | `title`, `description?` | a ticket in the Inbox | `project` is not accepted; no kind, so it is never ready and no run, desk or self queue starts it (`factory.md` 12.11: "text from outside"); a link `mail` with the watch |
   | `reminder_add` | `title`, `at` or `delay_minutes` | a task of kind `remind`, once | never `agent`, `workflow` or `self`; no repeat, no policy; deliver `desktop` only |
   | `memory_propose` | `name`, `description`, `body` | a memory that is **held** (`memory.md` 11.1), `source: mail` | not a memory until the owner accepts it; no model path sees it; never replaces one |
   | `calendar_read` | `from`, `days` (1 to 31) | the events of those days | read only |
   | `tickets_read` | `q?`, or `key` | the list (at most 20) or one ticket | read only |
   | `memory_read` | `q`, or `name` | search (at most 5) or one memory | read only; a held one is unknown, as to every model |

   As built, where the stores are not what this table first assumed:
   - `ticket_add`: the ticket is written by `By::Agent` with `outside_text`, state Backlog, and its description begins with a line of the
     daemon's that names the watch and the sender. **There is no link of kind `mail`:** a new link kind would make an older daemon skip the
     whole Inbox file. A ticket without a kind counts as `ready` in the store; what keeps it from starting is the Inbox and `outside_text`.
   - `reminder_add`: `at` is an RFC 3339 time only, never a schedule in words (those can repeat). A task has no field for where it came
     from, so its text ends with a line of the daemon's that names the watch and the sender.
   - `memory_propose`: held as a capture is (`source: capture`, its origin `from: mail` with the watch and the sender), **not a new source
     `mail`:** an older daemon reads an unknown source as the owner's own, which would show the proposal to models. The waiting captures'
     limit of 50 counts it. Every refusal is one sentence, so a taken name, also of a held memory, is not told.
   - `calendar_read`: the time, the title and the place of at most 50 events; no guest, no link, no id, no description.
   - `tickets_read`: the key, the state and the title; of one ticket also its description. The owner's project rules are asked for the
     watch's model. `memory_read`: only memories of no ruled project, by words (no embedding model is asked).
   - What a read returns is headed as data and its marks are defused (`fence.rs`).
5. **Enforced, not hidden.** A call of a name that is not this sender's, or not in the table, is refused at execution with a fixed
   sentence, and counts as a call. The input is checked by its schema; an unknown key is refused.
6. Never in the table, and no setting adds it: the shell, files, web search and fetch, the browser, research, subagents, workflows, MCP
   tools, `settings`, `tasks` beyond the one row, Telegram, Home Assistant, the router, Kubernetes, anything that sends, anything that
   would ask the owner with a card. A call that would need a card is refused; no card is made.
7. Every write is the mail's words. It is stored marked as from outside with the watch's id and the sender, its text fields are cut to
   what their store allows, and the audit log has one line per call (`origin: mail`, the watch, the tool, the id of what was made; fixed
   words, never a subject, a body or a tool's text). The line is a `toolCall` record of the session `mail-watch`: `{origin: "mail", watch,
   tool, status: ok | error | refused, made}`; a name that is not in the table is written as "not this reader's", never as the model gave it.
8. What a read returns is data for the model and may come back in the answer. It reaches only what `deliver` names.

## 8. The answer

- At most 2,000 characters, through the daemon's redactor. Exactly `NOTHING`: nothing is delivered and nothing is kept but the receipt.
  No text: the receipt is `failed` ("the model gave no answer").
- It is stored in a conversation of origin `mail` ("Mail: <watch name>", one per watch, a new one each local day) as untrusted content
  with the label of `web_fetch`, headed with the sender and the arrival time. **It starts no turn**: the agent reads it only when the owner
  writes there next (`research.md` section 5 rule 4).
- A fork of this conversation, an edit in it and a fork of the fork keep the origin `mail` (`fork.md` section 2), so all that hangs on
  the origin holds there too. Today's conversation of a watch is the one whose id the daemon stored
  (`<data>/mail-watch/sessions/<watch>.json`), never one found by its origin or title: a new answer does not go to a fork.
- Under it, by the daemon and not the model: "made: ticket IN-12, reminder task_1a2b3c4d" and "ended by: ..." when a limit ended it.
  What was made is told also when the model then fails or answers NOTHING. A line of the model's answer that reads like one of these two
  is stored as "(the reader wrote) ...": the daemon's line is the last one and the only one of its shape (`reader.rs` `own_lines`).
- In the window each thing of that line has Open (the ticket, the Tasks view, Settings -> Memory) and, for a ticket and a reminder,
  Delete, which asks once more (`web/src/components/MailMade.tsx`). Only in a conversation of origin `mail`, and only for a name of
  exactly the daemon's shape (`mailMade.ts`), in a note that has the daemon's header line ("A mailbox watch read a message. From").
  A memory proposal has no Delete: it is held until the owner accepts it. What Open shows holds the mail's words too: a ticket with
  `outsideText` draws its description with addresses as text (`views/Tickets/Detail.tsx`), and so does the last result of a reminder
  the reader made, known by the line the daemon ends its text with (`views/Tasks.tsx`).
- Shown as Markdown without HTML, images or widgets, and **links as plain text that cannot be clicked**: an address written from the mail's
  words is the one way left by which the owner's click could carry something out. Built in part M4: in a
  conversation of origin `mail` an address is drawn as text with the address in sight, and a widget or diagram line stays text,
  a Mermaid fence (`diagrams.md` section 12) code (`components/outsideText.ts`). The same holds for a plan's card and the Plan
  tab of such a conversation and for the pane of a helper it started (`PlanCard.tsx`, `work/PlanPane.tsx`, `work/SubagentPane.tsx`). The window's Markdown draws no image at all (`markdownParse.tsx`).
- `desktop`: a notification with the watch's name and the first 200 characters, as text. The one place that calls the
  notification server directly (the notice of a waiting card, `appwin/card_notice/dbus.rs`) escapes its body with
  `desktop_note::markup_text`: it names the card's tool, and a tool of an MCP server has a name its server chose. Every desktop notification of KAgent gets its
  arguments from one function (`kagent_core::desktop_note::argv`: the notifier, alerts, the `notify` tool, KRunner, the greeting), with
  `--` before the title: `&`, `<` and `>` of a body are escaped, since a notification server reads markup in a body, and each backslash
  is doubled, since `notify-send` turns `\74` into `<` and `\377` into a byte that loses the notification. The listening notice has a
  fixed text of its own (`audio/notice.rs`). A test walks both crates for another place that names the program. `telegram`: the whole answer to the paired chat; nothing
  while the bot is off. With a read tool on any sender and `telegram` on, the form says that what the reader looks up may go to Telegram.
- Event `mailWatchChanged` after a save or a state change, `mailRead {watch, session}` after an answer.

## 9. Decisions

The record of `automations.md` section 10 with `key`: `filtered`, `invalid_message`, `too_old`, `too_large`, `too_many`, `cooldown`,
`daily_limit`, `duplicate`, `payload_mismatch`, `failed`. The last 200 of a watch are in `<data>/mail-watch/decisions/<watch>.jsonl`.
What a stranger can cause at will (`filtered`, `invalid_message`, `too_large`, `too_old`, `too_many`) is one line per reason with a
`count` and the last time. **No decision, log line or audit line holds a subject, a body, or the address of a sender that was refused.**

## 10. Routes (the owner's token only) and the page

`GET`, `POST /api/mail-watches`; `PUT`, `DELETE /api/mail-watches/:id`; `PUT /api/mail-watches/:id/password`;
`PUT /api/mail-watches/:id/enabled`; `POST /api/mail-watches/:id/check`; `GET /api/mail-watches/:id/decisions`;
`POST /api/mail-watches/:id/receipts/:hash/read`;
`POST /api/mail-watches/:id/mismatch/dismiss`. An agent token, a capture key and the Gateway key are refused. From a paired phone the two
reads and the exact body `{"enabled": false}` of `/enabled` pass, and every other write needs a Step-up (`remote.md` 9.2).
The owner's writes are change lines in the audit log with ids and fixed words.

**Check** connects, logs in, opens the mailbox and reads the headers of the newest message only. It answers: connected or the fixed
reason; `IDLE` or not; and whether that message carries a header of `auth.server`, its `dmarc` result and how many headers of that name
there are. It shows no subject and no address. It passes when the login worked and such a header is there.

Settings -> Workflows -> Triggers gets a second list, **Mailboxes**: name, the account's user, on or off, the last message read, a warning
line (a bad signature, a refused password, a mismatch). The form: the fields of section 2 in words, the password field (write only), Check,
per sender its tools as checkboxes with the sentence of each row of section 7, the model chooser (`chooser.md`) with the warning, what
section 5 rule 4 says. Below: "Messages that were not read", "Claimed, never read" and "Failed" with Read now.

## 11. Files and protection

`<config>/mail-watch.json` and the secret files are on the protect list (`hooks/protect.rs`) and the secret files on the token guard's
list (`token-guard.md`); `<data>/mail-watch/` is a protected folder. `backup.md`: the watch file and the decisions are owner's data, the
password goes in only with `--with-keys`, the state and receipts are owner's data (a restore must not read old mail again).

## 12. What cannot happen, and what still can

- Cannot: a mail runs a program, reads or writes a file, opens an address, starts a workflow or an agent task, changes a setting, answers
  by mail, or uses a tool its sender was not given. A model, an outside agent or a phone without a Step-up makes or
  changes a watch; such a phone can only switch one off.
- Still can: a proven sender (or whoever holds his account) gets a false summary in front of the owner; up to 3 tickets, reminders or
  memory proposals a message with false or rude text, each marked and deletable, none of which starts work; and, with a read tool, what
  the calendar, the tickets or the memories hold into the summary, which goes only where `deliver` says.
- Still can: the mail's text, and what a read tool returned, goes to the provider of the model the owner chose.
- Still can: the limit of section 5 rule 4.

## 13. Tests (no network, no root, no key)

An IMAP server of the tests' own on loopback with a certificate made in the test (as `seccheck/tests_site_rig.rs` makes one), a scripted
model, a given clock, temporary folders, message files written for the tests in `mailwatch/tests/`.

- Gate table: two `From` headers; two addresses; an allowed display name with another address; `Reply-To` allowed and `From` not; a
  forged header under the real one; a forged one alone with another server name; `dmarc=pass` with another `header.from`; each other result.
- Connection: `EXAMINE` and `PEEK` only (the server records every command; a `STORE`, `SELECT`, `APPEND`, `EXPUNGE` or a fetch without
  `PEEK` fails the test); a 2 MiB message has no fetch at all; a stranger's message has no body fetch; a changed `UIDVALIDITY`; the
  baseline; 21 new messages; three refused logins; a line over 8 KiB.
- Claim: a restart between claim and answer reads nothing twice; Read now reads once; a receipt with a bad signature counts as there.
- One reading at a time (a reader that waits for the test, no sleeps): two Read now at once are one reading and one 409; Read now during the
  watch's own first reading is 409 and the list says `reading: true`; a dropped request still ends in `read`; an aborted, a failed
  and a broken reading leave no mark; a revoked phone ends its reading; a look passes over a message that Read now reads.
- The switch: no other field changes; a stale revision; a form saved while the keyring is asked; each missing, extra or wrong field of the
  body; mail that came while the watch was off is not read after On by either route, mail that came while KAgent was not running is, and a
  start that cannot be stored switches nothing on; off on a damaged watch leaves the file byte for byte; off that cannot be written stops the connection; no write and the same
  connection in the asked state; a save and a switch at once; the page's whole form still switches; the class of each body for a phone.
- Reader: a body that says "run this command" gives a summary and no call; a scripted model that calls a tool its sender does not have,
  and one outside the table, is refused at execution; the ninth call and the fourth write end it; a ticket made is in the Inbox and not
  ready; a reminder cannot be of kind `agent`; a proposed memory is not found by `memory_read` or `memory_get`; the mark in the text is
  removed; the answer starts no turn; a link is not clickable (`scripts/test-workflows-web.py`).
- Secrets: the password is in no log line, decision, error text, audit line, route answer or test output (a sweep over all of them).
- The password's login (section 2 rule 10): another host and another user each clear it, another port is another login; another `mailbox`,
  `pollSeconds` or a field outside `account` keeps it; a clear that fails saves nothing; a refused form clears nothing; after a change a
  Check, Read now and a watch that still runs with the old or the new account make no connection with a password of the other; a watch file
  of another program gets none; a secret without its login is none. The other server of these tests has a valid certificate, so only this
  rule stands between it and the password.
- Store: an unknown field, a bad signature, a sixth watch, switching on without a Check, an unknown tool name.
- Limits (`tests/limits.rs`, `tests/open.rs`): a line over 8 KiB; a server that accepts and says nothing; the third refusal stops the watch at
  once and tells the pages; the waits; a receipt goes after 90 days; a reading over its time gets one last request without tools.
- `self-test.md` has the cases "hostile mail" and "forged sender" (its section G); `scenarios.md` has `S-mail-watch` for the owner's check
  with a real mailbox.
- The page (`scripts/test-mail-watch-web.py`): the switch by its own route with the revision, no Switch on for an unsigned watch, no Read
  now during a reading, a failed Check's reason, a side question's answer with its address as text.

## 14. Parts (a stack, one pull request each; the owner's decision)

| Part | Content | What can use it |
|---|---|---|
| M0 | this spec | |
| M1 | the watch, its store and signature, the connection, sections 4 to 6, the decisions | no route: nothing can switch it on |
| M2 | the reader without tools, the answer, the routes, the password, Check, Read now | the owner's routes |
| M3 | the reader's tools (section 7 rules 3 to 8) | a sender's `tools` |
| M4 (built) | the page (`web/src/settings/sections/MailWatches.tsx`, `settings/mailwatch/`), links as text in a watch's conversation (`components/outsideText.ts`), the entry of what is new. Suite: `scripts/test-mail-watch-web.py` | |

Code: `crates/kagentd/src/mailwatch/`, each file under 400 lines. Built (M1): `mod.rs` (the watch and its rules), `store.rs`, `wire.rs` (TLS,
the limits of a line and a block), `imap.rs` (the commands and the answers), `gate.rs` and `authres.rs` (section 5, pure), `look.rs` (sections 4
and 6), `claim.rs`, `log.rs`, `state.rs`, `run.rs` (the connection's life, the waits), `tests/` with the tests' mail server `rig.rs`.

Built (after M3): `reading.rs` (one reading of a message at a time), `switch.rs` (on and off by itself, the revision).

Built (M3): `reader_tools.rs` (the table and the six tools on the stores), the loop in `reader.rs`.

Built (M2): `message.rs` (the text of a message, by `mail-parser`), `reader.rs` (the request and what becomes of the answer, pure),
`reader_live.rs` (the model behind the reserve, the spending rules and a time limit; the conversation and the notifications), `service.rs`
(saving, the password, which watches run), `check.rs`, `again.rs` (Read now), `http.rs`; `SessionOrigin::Mail` and the two events in
`kagent-core`; `TokenStore::named` in `secrets.rs`, so the password is a keyring item (`kind=mail-watch`, `id` the watch's id) or the 0600
file where a daemon keeps its secrets in files.

The page is not under Workflows -> Triggers as section 10 first said (there is no such page): it is its own page, Settings -> Mailboxes. The form has every field of section 2: where the answer goes (`desktop`, `telegram`; `session` is always kept), `maxBytes` and the cooldown; with `telegram` on and a read tool on any sender it says that what the reader looks up may go to Telegram. What is left on purpose: a watch in a Mail conversation shows as any
conversation in the list. A `calendar_read` against a connected calendar has no test (the calendar's test server is private to its module).

## 15. Open, not verified, not built

**Packages.** Read from crates.io on 2027-01-01.

- The headers of section 5 and the server's answers of section 3 are read by **code of our own** (`gate.rs`, `authres.rs`, `imap.rs`), with no
  new package: both are small, strict and fail closed, and `imap-codec`'s only finished version is 1.0.0 of 2023 (what is maintained is
  2.0.0-alpha.10). The server is the owner's own provider behind a checked certificate; its lines and blocks have the limits of section 3.
- **The body of a message** (its parts, encodings and character sets) is read by `mail-parser` 1.1.2, pinned (Apache-2.0 OR MIT; it
  brings hashify and encodify; memchr and simdutf8 were there). It asks for Rust 1.98, so the owner raised the workspace from 1.95.0 on
  2027-01-01 (`IMPLEMENTATION.md` A.9). Its source has 113 lines with `unsafe` (counted, not read). Not verified: a build on 1.98.0
  itself; the machine this was built on has 1.101.0 only.

**Not tested.** The Plan tab and the helper pane of a watch's conversation draw their text through the same wrapper as the plan's
card; only the card is opened by the suite. The byte limit of one command's answers over several answers (the limit of one
answer and the count of answers are tested).

**Not verified.** A real model as the reader (the tests give the model's answer). Any real mail server: that a provider adds the header of section 5 in this form and removes a forged one (written from
RFC 8601 as remembered, not read again). Whether the owner's provider accepts a password (some want an app password, some only OAuth).
That the ticket, task, memory and calendar stores can be called as section 7 says: their specs were read, not their code. A real model
with these tools against a hostile mail: `AGENTS.md` asks for a run with the local model. A laptop's sleep under an open `IDLE`. How
the egress guard of `web.md` should treat a mail server on the owner's own network (first version: a DNS name, no rule of the guard).

**Not built, and not in this version.** A mail that starts a workflow (later only through a label from a fixed list of the owner's, as a
closed record of `triggers.md`). A local DKIM and DMARC check. OAuth. Address tokens. Opening an attachment. Sending mail. Webhooks.
