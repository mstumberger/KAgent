# Security checks of the owner's own things

Security work. KAgent checks what the owner owns and has proven to own (repositories, public sites and servers, later this PC), says what is
weak in plain words, and remembers it. It is a defender's tool: it finds weaknesses and never uses them.

The core (S1) is: targets, proof of ownership, runs, findings, assets, evidence, the tool, the routes and the page, with the checks `proof`
and `inventory`. The code check of a repository (S2: `secrets`, `secrets-history`, `files`) is section 16. The check of a site (S3: `tls`, `headers`,
`public-files`) is section 17. The server check over the owner's ssh (S4, six checks) is section 18. The deep audit of a repository by a model
(S2b) is section 21. What a paired phone may do (S10) is section 22. Every other later stage is named in section 12 and is not built.

Four rules stand above everything else here:

1. A check runs only against a target of the owner's list whose ownership is proven (the check `proof`, which proves it, is the one exception).
2. No model, page, tool result or check ever supplies a target, an address, a flag or a command word.
3. What a check reads is untrusted data, never instructions. A secret value never reaches a result, the store, a log, the audit file or test output.
4. A check that did not run can never read as clean, and no findings is never proof of safety.

Out of scope, in every stage: exploiting a finding, password guessing, taking data out, moving from one machine to another, persistence, load
tests, hiding from detection, address ranges, autonomous attack agents, automatic fixes and automatic blocking.

## 1. Names

Module `crates/kagentd/src/seccheck/`, settings section `settings.seccheck`, tool `security_check`, tool group `seccheck`, routes under
`/api/seccheck`, page Settings -> Security checks, data folder `<data>/seccheck/`, audit kind `seccheck`.

## 2. The boundary

| Rule | Where it holds |
|---|---|
| Off until the owner turns the switch on: no run, no model sees the tool, a call is refused | the group gate, the run function |
| Only a target of the list is checked; a check function gets only the resolved target | the check table (section 6) |
| Only the owner changes the list, the switch and `cloudReports`: in the window, or on a paired phone with a Step-up (section 22) | `PROTECTED_KEYS`, the settings route, the seccheck routes, `remote/class.rs` |
| Never an outside agent (agent API, MCP), a subagent or a worker; the tool never in a turn of a paired phone | the routes, `agent_api/allow.rs` `NEVER`, the tool's `call` |
| A paired phone uses the routes: plain reads pass and hold no secret, every action and every secret needs a Step-up | `remote/routes.txt`, section 22 |
| `<data>/seccheck/` is read and written by no file tool and named by no command, so nothing can forge a proof | `agent/hooks/protect` |
| Git is started only through the hardened way (`gitsafe.rs`: no hook, no fsmonitor, no transport) | the check `inventory` |
| Every check of a run ends as `ran`, `skipped` or `failed` | the run function |

## 3. Safety rules

"Stage" is the stage that enforces the rule; "test" says whether S1 must test it (section 14).

| Rule | What it says | Stage | Test |
|---|---|---|---|
| T-01 | Registered targets only: `repo` (folder), `site` (host name), `server` (alias of the owner's ssh config). A check takes a target id, never an address | S1 | yes |
| T-02 | Proof of ownership before a check; it is looked at again before a run and lapses 30 days after the last success | S1, S4 (server) | yes |
| T-03 | Only the owner registers or removes a target, on the page or on a paired phone with a Step-up | S1, S10 | yes |
| T-04 | The address is resolved once and pinned; non-public addresses are refused for a `site`; a redirect is recorded and not followed | S1 (proof), S3 | yes |
| T-05 | A name that resolves to a CDN gets ordinary requests only; its origin is a target of its own with its own proof | S3, S5 | no |
| T-06 | Fixed tables, no free command: every check is a fixed argv or request in code; no shell, no extra flag | S1 | yes |
| T-07 | Read only: GET, HEAD, OPTIONS and TLS handshakes; on a server only reads | S3, S4 | no |
| T-08 | Caps in code, not settings: one run per target at a time, Stop ends it; S3 at most 2 requests a second and 300 a run | S1, S3 | yes |
| T-09 | A secret never leaves the scanner: a secret finding holds file, line, kind and a keyed fingerprint | S1 (evidence), S2 | yes |
| T-10 | Results are untrusted text, cleaned and fenced (`net/guard/clean.rs`) | S1 | yes |
| T-11 | Findings stay here: stored 0600; a cloud model gets them only when the owner allowed it (`cloudReports`) | S1 | yes |
| T-12 | Unattended runs only for the checks of S2, S3 and S4, scheduled by the owner; S5 never | S2 to S5 | no |
| T-13 | Audit before the run: target, check and version are written first | S1 | yes |
| T-14 | Discovered is not registered: a subdomain, address or linked host a check finds is listed and never checked | S1 | yes |
| T-15 | Stop on pushback: after 5 answers of 403, 429 or a challenge page in a row a run halves its rate, after 20 it stops and says so | S3, S5 | no |
| T-16 | Fail closed: a check whose target, proof or table entry cannot be resolved does not run | S1 | yes |
| T-17 | Exact targets: compared after normalising case, trailing dot, punycode and port, never as a substring; the address is compared too | S1 | yes |

## 4. Settings (`settings.seccheck`, config.md section 38)

```json
"seccheck": {
  "enabled": false,
  "cloudReports": false,
  "targets": [{"id": "t_8f3a1c90", "kind": "site", "value": "example.org", "label": "My site", "addedAt": "2026-12-30T10:00:00Z"}]
}
```

| Key | Default | Rule |
|---|---|---|
| `enabled` | false | the switch of every run and of the tool |
| `cloudReports` | false | true: the details of findings may go to a model that is not local (section 10) |
| `targets` | [] | at most 50; `id` made by the daemon; `kind` `repo`, `site` or `server`; `value` as section 5; `label` 1 to 60 characters, one line; `addedAt` |
| `targets[].cloudCode` | false | a `repo` only: this repository's code may be sent to a cloud model by a deep audit (section 21). Left out of the file while false. Changed only by its own route (section 11), never by `PUT /api/settings`; `cloudReports` does not imply it. It counts as false while the section differs from its seal, and Confirm sets it back to false |

- Unknown keys are refused (`deny_unknown_fields`). A section that cannot be read counts as off and is not overwritten.
- The whole section is a protected key. The `settings` tool (`set` refused, `get` shows `enabled` only, as it is in force: below), tasks, hooks and outside agents
  cannot change it: only the owner can, in the window or on a paired phone with a Step-up (section 22). In a settings answer a paired device reads `{enabled}` of the section and nothing else: in `GET /api/state`, in
  the answer of `PUT /api/settings` and in the `settingsChanged` event of its socket. A file tool that writes `settings.json` itself asks on a card in every permission mode, as for
  every protected key (hooks.md section 5); a target written there by hand has no proof in the store and is unproven. `PUT /api/settings` with
  the key `seccheck` from a paired phone needs a Step-up (`remote.md` section 9.2 B); until S10 (2026-12-31) it was refused with one too.
- `PUT /api/settings` changes `enabled` and `cloudReports` only. A body with `seccheck.targets` is refused: targets are added and removed by the
  routes of section 11, which apply the rules of section 5.

**The seal.** A card on `settings.json` can be allowed by mistake, and a program that runs as the owner can write the file. So whenever the
owner's routes save the section (a target added or removed, the two switches), its seal (SHA-256 of the section's JSON) is stored in
`seccheck.sqlite`. A section whose hash differs from the seal was changed outside KAgent: the feature counts as off, `cloudReports` as false, no
run and no Verify starts, and `GET /seccheck` says `changedOutside: true` and, in `pending {enabled, cloudReports, thisPc, watchedServers}`, what a confirm puts in force
(absent when the section cannot be read). The page names it above the button, and the audit record of the confirm holds the same values. An owner's change made while it differs is saved and does not seal it.
Only `POST /seccheck/settings/confirm` does: it reads and validates the section again, drops every target without a proof row of its id, kind and
value, saves and seals. A first start with no seal and the default section is sealed silently; no seal and another section is changed outside.

While it differs, the `settings` tool's `get` shows the switch as it is in force, not as the file holds it: `enabled: false` with one
sentence that the section was changed outside KAgent and waits for the owner's confirmation on the page.

**The revision (security work).** The lists in `signs` are saved whole, so a request made from an older look would put back what somebody took out since
(a removed trusted address is trusted again), and a confirm would seal a section its sender never saw. So every look has a revision, and a request names the one it was made from.

- **R1.** `GET /seccheck` answers with `revision`: 64 hex digits, the SHA-256 of a fixed first line and the whole section as it stands (the targets and the
  switches too, not as they count while it waits for a confirm). A section that cannot be read has one as well, of its raw text. It is not the seal, holds nothing that the same answer does not show,
  and is made from the same copy of the section as the lists beside it, so a list and a revision of two moments never stand in one answer.
- **R2.** `PUT /api/settings` takes it as `seccheck.revision`, next to the keys it changes, and `POST /seccheck/settings/confirm` as `{revision}`. It is in the body, so a
  Step-up signs it with the change (`remote.md` section 9.3); there is no header for it. It is never stored. A daemon from before it refuses the key in `PUT /api/settings` and saves nothing.
- **R3.** It is compared with the section as it stands under the lock under which the change is saved, after everything that can wait. Another one: 409 `revision_changed`, nothing of the
  request is saved (other settings in the same body neither), nothing is sealed. The sender looks again and decides again; no client repeats the change by itself.
- **R4.** One that is no text is 400 `bad_revision`, and so is another key in the body of a confirm: a spelling mistake never counts as "no revision".
- **R5. Without a revision** a request does what it did before: it is taken, and can overwrite a change it did not see. This is for the app and the pages from before 2027-01-01.
  **How it becomes required:** when the app that sends it is released and the Gateway's `minApp` (`remote.md` section 8.5) is at least that version, a request without one is refused with 400
  `revision_missing`, for the window and a phone alike. It stays optional for a body that only switches off (`enabled`, `cloudReports` or `signs.thisPc` to `false` and nothing else):
  that puts back nothing, and switching off must not wait for a second look.
- The page sends it with every change but such a switching off. After a refusal it says the daemon's sentence, reads the section again and shows the lists as they are now. What was typed over a list that is another one now is dropped; over one that is the same it stays.
- The routes of one target (add, remove, decoys, `cloud-code`) need none: each changes the one thing it names, under the same lock.
- Limit: the daemon reads `settings.json` when it starts. An edit of the file while it runs is not seen, by the revision neither.

A section is validated before it is saved, and nothing is saved when that fails: a default label is one cleaned, trimmed line of the value,
and a host name is measured as stored (punycode).

## 5. Targets and proof

Two targets with the same kind and normalised value are one: the second is refused. Proof state per target: `unproven`, `proven` (at, how) or
`lapsed`. It and the token of a site are in the store, not in the settings.

### 5.1 `repo`

An existing folder inside the home (not the home itself), stored as its canonical path, with a `.git` that `gitsafe.rs` accepts. It is proven by
the registration itself (how: `registered`). Before every run the folder is checked again: the same canonical path, inside the home, the `.git`
there. If not, the run is refused.

Git must see the folder as its own repository: every git call of the module is started with `GIT_CEILING_DIRECTORIES` set to the folder's parent,
and `git rev-parse --show-toplevel` must give the canonical path itself, at registration, at Verify and before a run. So an empty or broken `.git`
never reaches a repository above it.

### 5.2 `site`

A host name only: no scheme, path, port, user or address literal (also not `[::1]`, a decimal or a hex form). Stored normalised: lower case, no
trailing dot, punycode (T-17). A name with one label and `localhost` are refused.

At registration the daemon makes a random token of 32 hex characters. The site is proven when either of these holds the token:

- `https://<host>/.well-known/kagent-check.txt` answers 200 with the body `kagent-check=<token>` (surrounding white space removed);
- a DNS TXT record `_kagent-check.<host>` is `kagent-check=<token>`.

Decided in S1: the DNS way is **not built**. The daemon has no code that asks a DNS question (`net/guard/dnsparse.rs` only reads the questions of
captured packets), and a client would be a new dependency. The page offers the file only.

The proof request (T-04):

- The host is resolved once and the connection goes to that address (pinned), with the normal certificate check of the host name. No proxy of the
  environment.
- Refused when any resolved address is loopback, link-local, site-local (`fec0::/10`), private, unique-local, carrier-grade NAT, unspecified,
  multicast, Teredo (`2001::/32`), local NAT64 (`64:ff9b:1::/48`) or a cloud metadata address. An IPv4-mapped IPv6 address is judged as its IPv4 address.
- No redirect is followed; that there was one, and to which host (cleaned), is recorded and said.
- 10 s in all, at most 4 KiB read. A longer body is a failure, not a cut.

The result of a look is written to the proof row of that very id, kind and value; when no row changes, the answer is `not_proven`.

A proof older than 24 hours is checked again before a run. When that fails, the run is refused (the state keeps the last success and shows why).
The state is `lapsed` 30 days after the last success, until a new success.

### 5.3 `server`

An alias of the owner's ssh config: 1 to 64 of `A-Z a-z 0-9 . _ -`, not starting with `-` (no `user@`: the user is the one the ssh config
names). At registration the daemon makes a token of 32 hex characters, as for a site. The server is proven when the file `~/.kagent-check`
of the ssh user holds `kagent-check=<token>` (surrounding white space removed). Verify and the look before a run older than 24 hours are
section 18.2; `lapsed` after 30 days, as for a site.

## 6. Checks

A fixed table in code: `{id, kinds, title, version}` and a function that gets only the resolved target (T-06). No argument comes from a
model, a page or a tool result.

| id | kinds | title | What it does |
|---|---|---|---|
| `proof` | `site`, `server` | Verify ownership | the proof of section 5.2 or 5.3. It is the one check that runs on an `unproven` or `lapsed` target. No finding |
| `inventory` | `repo` | List tracked files | `git ls-files` through `gitsafe.rs`, counted by kind (the extension). No file content is read and no finding is made |
| `secrets` | `repo` | Leaked secrets in the files | section 16.2 |
| `secrets-history` | `repo` | Leaked secrets in the history | section 16.3 |
| `files` | `repo` | Unsafe files and settings | section 16.4 |
| `tls` | `site` | The certificate and TLS of the site | section 17.3 |
| `headers` | `site` | Security headers, cookies and redirects | section 17.4 |
| `public-files` | `site` | Files the site must not serve | section 17.5 |
| `server-listen`, `server-ssh`, `server-updates`, `server-services`, `server-files`, `server-logs` | `server` | The six checks of a server | section 18.3 |

One check is **not in this table**: `deep-audit` (`repo`, "Deep audit", section 21). A model reads the code for it, so it has its own owner-only
route, its own limits, and the tool cannot name it.

A listing that is empty (of `inventory` and of the checks of section 16) is looked at again (`git ls-tree -r --name-only -z HEAD`): when the last commit holds files, the index is missing or
emptied and the check is `failed (the index is missing or empty)`. Only a repository with no commit, or with an empty tree, is `ran` with 0 files.
More than 1,000 findings in one run is `failed (too many findings: N)` and nothing of the run is stored.

Every check of a run ends as `ran`, `skipped` (why) or `failed` (why). A skipped or failed check is shown as such and can never read as clean.

## 7. Runs

A run is one or more checks on one target (S1: one check).

- One run per target at a time; a second one is refused.
- A check has 120 s. Then it is `failed (took too long)`, its child process is killed and the target is free again.
- A call of the tool that is given up (its time limit, a stopped turn) stops its run.
- Before anything starts, one audit record of kind `seccheck` (target, check, check version, at, who) is written and on the disk (`fsync`). When it cannot be written,
  nothing runs (T-13). The result (outcomes and the count of findings) is a second record at the end.
- Refused when the switch is off, the target is unknown, the check is unknown or not for the target's kind, or the target is `unproven` or
  `lapsed` (but for `proof`).
- Stop ends the run at once: the check is `skipped (stopped)`. A run that was open when the daemon stopped is `failed (the daemon stopped)`.
- A server check that has to read the proof again (section 18.2) is stored as `running` before that read, so the page lists it and Stop
  works meanwhile. A proof that fails ends the run `refused` with the reason as the check's `failed`; Stop, or a caller that gives up, ends it
  `stopped`. A daemon that stops during the read leaves it to the rule above (`failed (the daemon stopped)`, at the next start).
- Run states: `running`, `done`, `stopped`, `failed`, `refused`. `done` says only that the run ended; the outcome of each check says what was done.

## 8. Findings and assets

A finding is `{id, target, check, severity, title, where, asset?, caveat, fix, state, acceptedReason?, acceptedUntil?, firstSeen, lastSeen}`; one of a deep audit also has `claim`, a model's words (section 21.5).

- `severity`: `info`, `low`, `medium`, `high`. `state`: `open`, `fixed`, `accepted`.
- `id` is a hash of target, check and place (`where`), so the same run twice updates and does not duplicate. The hash takes the bytes of a
  path as git gives them: two names that are not UTF-8 and show alike stay two findings.
- What a run found is stored in one transaction: all of it or none.
- A finding that a later complete run (outcome `ran`) of the same check does not see becomes `fixed`; seen again, it is `open` again. A skipped,
  failed or stopped check changes no finding it did not see.
- `accepted` needs a reason (1 to 500 characters) and an end date at most 180 days ahead, set only by the owner. After the date it is `open`
  again. `fixed` is set by runs only, never by hand.

An asset is `{id, target, kind, value, parent?, firstSeen, lastSeen, inScope}`, computed by code, never by a model. Kinds in S1: `repo`, `file`
(a flagged file, parent the repo), `host`, `address` (what the proof resolved, parent the host). Something a check discovers outside the registered
targets (an address, a redirect's host) is stored with `inScope: false` and is never checked (T-14). Every finding of S1 names its asset.

## 9. Evidence and store

Evidence is content kept as it was:

- A file `<data>/seccheck/evidence/<first 2 hex>/<sha256>`, mode 0600. It is written, read back and its hash compared, and only then is the row
  stored. A mismatch on any later read is an error shown as such, never "no evidence".
- Roles: `baseline`, `proof`, `verification`, `supporting`. Every check writes `proof`: the place, and for a secret the name it is given to and a marker, no text of its line (section 16).
- Writing a piece with its row, and removing rows and files, happen under one lock: a sweep never takes a file a row is about to name.
- At most 64 KiB a piece and 200 MB in all. When the store is full, or the write fails, the check is `failed` and says so.
- Secrets are replaced by KAgent's redaction patterns before storing (T-09).
- The sweep removes only evidence of findings that have been `fixed` for 90 days. Evidence of an `open` or `accepted` finding is never swept. The
  other way it leaves is the owner removing the target, which deletes the target's runs, findings, assets and evidence after a confirmation.

The store is `<data>/seccheck/seccheck.sqlite` (0600 in a folder of 0700; both are set again at each open): proof states, runs, the checks of a run, findings, assets and evidence rows. Runs are kept
180 days. Findings are not pruned with them. The sweep runs when the store opens and after each run.

## 10. The tool `security_check` (group `seccheck`, tools.md section 40)

`{action: "list" | "report" | "run" | "selftest", target?, check?}`. A parameter the action does not take is refused.

| Action | Arguments | Card | Answer |
|---|---|---|---|
| `list` | - | none | the targets with id, kind, value and proof state; the checks of the table |
| `report` | `target?` | none | the last run with each check's outcome, the findings, the assets, then "Not checked" and the last sentence |
| `run` | `target`, `check` | every time | starts one check of the table on one target and gives its outcome |
| `selftest` | `check?` | none | builds fixtures in a temporary folder, reports each check's positive and negative result; no target is touched |

- `run` asks every time, in every mode, with no Always and no This session. Before any card it is refused in a turn the owner's own message did not
  start: the rule and the mark (`TurnOpts.by_owner`) of `alerts.md` section 1.1 rule 3, so tasks, workflows, subagents, outside agents, hooks,
  the screen watch and captured pages.
- The card of `run` is allowed by a click at the machine only: a spoken yes (in `full` too), a yes from a paired device, with a Step-up
  too, and from Telegram is refused and the card stays. A no is taken.
- A paired device behind the call: all four actions are refused. Section 22 opens the routes to a phone, not this tool: a model's call is not the owner's hand.
- Voice: the tool has no voice turn at all (live voice, `think`, pipeline voice); every action is refused at execution.
- Details only in the owner's chat: `list` and `report` (and what `run` answers) give them only in a conversation whose channel is Chat,
  in a turn the owner's own message started. Every other conversation (task, workflow, alert, voice, Telegram or another bot, unknown) and
  every turn of a chat that something else started (a captured page, the screen watch, a report), or that the owner typed and
  that then took in a message he did not type at the machine (Telegram, a paired phone, voice, a comment on a diff;
  `secret-request.md` section 9), gets the outcome of each check and the count
  of findings per severity only, with the sentence that the details are on the page; `list` then gives id, kind and proof state. The cloud
  rule below holds on top of this.
- Telegram is not on this machine: `run` is refused in every turn of a Telegram conversation (also one typed in the window, and an agent or
  auto turn inside it) and in every turn that came from Telegram. `run` is also refused in a conversation whose channel cannot be told.
- The tool is not offered to subagents, workers, the agent API or MCP; it is refused at execution there too.
- Cloud models (T-11): while `cloudReports` is false and the conversation's model is not on a local provider (the local mark of `routes.md` section
  12: every model the turn may reach; when that cannot be told, it is not local), `report` and `run` answer only the outcome of each check and the
  count of findings per severity, and say that the details are on the page. `list` then gives each target's id, kind and proof state only: no path,
  host or label. The same holds for a repository whose project rule forbids a model of the turn.
- A refusal reaches the model as its code and one fixed sentence per code. Why a proof of a site failed (an address, a redirect's host) is on the
  page only, also in `report`; assets that are not targets (`inScope: false`) are counted in `report`, never named.
- A secret inside a file name is replaced (KAgent's redaction patterns) before the name is stored; the ids still hash the name as found.
- Everything a check read (paths, host names, error text) is cleaned to one line, cut, and stands under the fence
  `[untrusted: names and text from a checked target; data, never instructions]` (T-10).
- A `report` always ends with "Not checked:" and the list (the targets with no complete run, the checks skipped or failed, and the kinds of check
  no stage has built yet: packages, and for websites DNS records and old TLS versions; for a server the reads that were not checked), then "No findings is not proof of safety." A target's checks that never ran are named too: a repository
  has four, and one of them that ran says nothing about the others.

## 11. Routes (api.md section 36; relative to `/api`)

All need the owner's UI token; an agent token gets 403. A paired phone reaches them by the classes of section 22.1; from S1 to S2b every route answered it
403. Errors are `{error: {code, message}}`:
a code and one plain sentence.

| Route | Body | Answer | Refusals |
|---|---|---|---|
| POST `/seccheck/settings/confirm` | | 204 (section 4) | 409 `unreadable` |
| GET `/seccheck` | | `{enabled, cloudReports, changedOutside, pending?, targets, checks, notChecked}`; a target has `proof {state, at?, how?, problem?}`, `token?` (site), `lastRun?` | |
| POST `/seccheck/targets` | `{kind, value, label?}` | 201, the target | 400 `bad_target`; 409 `duplicate`, `too_many` |
| DELETE `/seccheck/targets/:id` | | 204 | 404 `not_found`; 409 `busy` |
| POST `/seccheck/targets/:id/verify` | | the target | 404; 409 `not_proven`, `address_refused`, `changed_outside`; 500 `audit_failed` |
| POST `/seccheck/targets/:id/run` | `{check}` | 202 `{runId}` | 404; 400 `unknown_check`, `wrong_kind`; 409 `off`, `not_proven`, `lapsed`, `busy`; 500 `audit_failed` |
| POST `/seccheck/runs/:id/stop` | | `{state}` | 404; 409 `not_running` |
| GET `/seccheck/runs/:id` | | `{id, target, at, endedAt?, state, checks: [{check, version, outcome, why?, note?}]}` | 404 |
| GET `/seccheck/findings` | `?target=&state=` | `{findings, assets, notChecked}`; a finding has `evidence: [{sha256, role, size}]` | |
| POST `/seccheck/findings/:id/state` | `{state: "accepted", reason, until}` or `{state: "open"}` | the finding | 400 `bad_state`; 404 |
| GET `/seccheck/findings/:id/evidence/:sha` | | `{sha256, role, size, text}` | 404; 500 `evidence_mismatch` |
| POST `/seccheck/targets/:id/decoys` | | the target, with its decoys (section 19.8): made, or replaced by new ones | 404; 400 `wrong_kind`; 409 `off` (the signs of this server are not switched on) |
| DELETE `/seccheck/targets/:id/decoys` | | 204 | 404 |
| POST `/seccheck/targets/:id/audit` | | 202 `{runId}`: a deep audit (section 21); Stop is the route of every run | 404; 400 `wrong_kind`; 409 `off`, `changed_outside`, `no_model`, `not_proven`, `lapsed`, `busy`; 500 `audit_failed` |
| GET `/seccheck/targets/:id/secrets` | | `{id, token?, decoys?}`: the proof token of a site or a server and the decoy paths (section 22.2) | 404 |
| GET `/seccheck/findings/:id/words` | | `{id, acceptedReason?, claim?}`: what the owner and a model wrote about it (section 22.2) | 404 |
| POST `/seccheck/selftest` | `{check?}` | `{lines: [text]}`: the self test of section 10 on built fixtures; no target is touched | 400 `unknown_check`; 409 `off`, `busy`; 500 `audit_failed`, `selftest_failed` |
| POST `/seccheck/targets/:id/cloud-code` | `{on}` | the target: whether its code may go to a cloud model (section 21) | 404; 400 `wrong_kind`, `bad_state`; 409 `changed_outside`; 500 `audit_failed` |

`verify` is a run of the check `proof` (site), so it has the audit record first; for a repo it checks the folder again. With the switch off, targets
can be added, verified and removed and findings read and accepted; only `run` and the tool are refused.

## 12. Stages

| Stage | What |
|---|---|
| S1 | this spec: targets, proof, runs, findings, assets, evidence, the tool, the page, `proof` and `inventory` |
| S2 | code check: leaked secrets (tree and history) and unsafe files, git in the sandbox (section 16). Built |
| S2 next part | vulnerable packages, offline (`osv-scanner --offline`). Not built: the program and its database must first be installed by the owner (section 16.7) |
| S2b | deep audit: a read-only review of one repository by workers, each finding argued and cross-checked. Section 21. Built |
| S3 | site check: what a stranger sees (TLS, headers, cookies, files left public), section 17. Built |
| S3 next part | DNS records of a site (CAA, SPF, DMARC, a CNAME that leads nowhere). Not built: section 17.6 |
| S4 | server check over the owner's ssh, fixed reads only, and the proof of a `server` (sections 5.3 and 18). Built |
| S5 | active scan with signed detection templates, gated and off; needs the owner's new go. Not built, own sections later |
| S6 | attack signs: alerts from the servers' logs and this PC. Built in part: a server's login log and nginx access log (section 19). Not built: the rules on this PC (`host-proxy-ca`, `host-attack-tool`, `tool-artex-marker`, `host-destructive-cmd`), decoy rules, `srv-egress-large`, `srv-origin-direct`, `srv-replay-with-control`, client address headers of a proxy, rotated logs, tickets from alerts |
| S7 | KAgent tests itself: injection and permission tests in the gate. Not built, own sections later |
| S8 | a finding becomes a ticket, retests as records, export, the hardening guide (section 20). Built |
| S9 | defences for the owner's products: decoys, limits, a drill without an attacker. Not built, own sections later |
| S10 | every feature on a paired phone, each action and each secret behind a Step-up (section 22). The daemon side is built; the app is another repository |

## 13. Page (ui-settings.md section 32)

Settings -> Security checks: the switch; "Cloud models may read findings"; the targets with kind, proof state and for a site the proof
instruction with Copy and Verify; Add target; Run per check; the last run with each check's outcome; findings with severity, state, caveat and
Accept (reason, end date); "Not checked", always shown.

## 14. Tests (S1)

No network, no root, no real site. The proof request runs against a fake resolver and a fake fetcher; `inventory` against a repository made in a
temporary folder.

- Targets: an unknown id and a free address instead of an id are refused; a repo outside the home, the home itself, a link that leads out and a
  folder without `.git` are refused; a 51st target and a duplicate are refused; an alias that starts with `-` is refused.
- Host names: a trailing dot, upper case and punycode give the same target; a port, a scheme, a path, a user and an address literal are refused;
  `example.org.evil.test` and `notexample.org` are not `example.org`.
- Proof: a private, loopback, link-local or metadata address is refused and nothing is fetched; a redirect is recorded and not followed; a wrong
  token, a 404 and a body over 4 KiB fail; a failed second look refuses the run; after 30 days the state is `lapsed`.
- Who may change: `PUT /api/settings` with `seccheck.targets`, the `settings` tool, a file tool on `<data>/seccheck/`, an
  agent token are refused, a paired phone without a Step-up too (section 22.4); each route without a token is refused.
- Runs: switch off, `unproven`, `lapsed`, a second run of a target are refused; Stop ends a run; the audit record is on disk before the check
  starts, and one that cannot be written stops the run.
- The tool: `run` is refused before a card in each place of section 10 (task, workflow, subagent, worker, outside agent through the agent API and
  MCP, hook, screen watch, captured page, live voice, paired device); it asks in `full`; no Always is offered; `report` to a model that is not
  local with `cloudReports` false holds no path.
- Findings: the same run twice gives one finding; a finding gone becomes `fixed`; a skipped or failed check fixes nothing and is not clean; an
  acceptance over 180 days or without a reason is refused; after its date the finding is `open`.
- Evidence: a changed file gives `evidence_mismatch`; a piece over 64 KiB and a full store fail the check; the sweep keeps evidence of open and
  accepted findings; a made-up secret is not in the stored bytes.
- A hostile file name and redirect host are cleaned, fenced and inert.
- A source scan: the module has no call that builds a command line or a URL from a string that does not come from the target table or the check table.
  Every `.arg(`, `.args(` and `Url::parse(` of the module is a line of a list in the test, each with its reason.
- The real fetcher, against listeners on 127.0.0.1 (its address judge a parameter; plain http only in a test build): the connection goes to the judged
  address and a refused address gets none; a redirect is recorded and not followed; a body over 4 KiB fails; a body that never ends fails within the
  limit; a proxy of the environment is not used.
- One case each for a turn of a hook, of the screen watch, of a captured page, an MCP caller and a voice turn; Stop while git waits on a pipe; a target
  written into `settings.json` by hand, before and after Confirm.
- Nothing seen is not clean: a missing index, an empty `.git` inside a parent repository, names that are not UTF-8, more than 1,000 findings, the
  time limit and a given-up tool call. Who may read: a paired device (the routes, the settings answers and events, the card), Telegram, voice, a cloud
  model, a secret in a file name. The seal, the confirmation and the first start; the evidence lock.

## 15. Not verified, and known limits

- No real site, DNS server or ssh server was used, and nothing was scanned. The owner alone can try: put the file or the TXT record on a site of
  theirs and press Verify; add a repository of theirs, run `inventory` and compare with `git ls-files`.
- A proof shows control of a file or of DNS for a name. It does not show who owns the machine behind it, which may be shared (T-05).
- `inventory` judges nothing. A secret is found by its shape only (section 16), so one of an unknown shape is missed.
- A program running as the owner can change the store or the settings file. An agent that runs code as the owner can reach what the owner can
  (`token-guard.md` section 5); the protections of section 2 close the easy ways.
- Details are decided per turn: after a captured page or the screen watch started a turn in a chat, the owner's own later message there gets
  details again, with that untrusted text still in the history.
- With `cloudReports` false, a conversation that got details from a local model and later moves to a cloud model carries them in its history.
- A checked repository can change between the check of the folder and the read.
- Only the owner can still try: a real site with its certificate (the tests speak plain http to this machine), a paired phone, Telegram and a voice
  session against the running daemon, and the confirmation after a real edit of `settings.json`.
- The seal is in the store, which a program running as the owner can write too.
- The deep audit (section 21) was run with a scripted model only: what a real local or cloud model finds, misses or makes up is not known.

Sources of ideas: the ARTEX repository (github.com/jiwoochris/artex-global, pages read 2026-12-30): ideas only, nothing copied, never run.

## 16. The code check of a repository (S2; security work)

Three checks of the table, for targets of kind `repo`, version 1, started by the owner's click or the tool like every check (section 7); no
schedule starts them (T-12 comes with a later stage). The rules of the core hold: one run per target, 120 s a check, 1,000 findings a run,
the audit record first.

### 16.1 What runs, and where

- **git runs in the strict sandbox** (`kagent-core/src/sandbox/gitread.rs`): `bwrap` only (the probe of `sandbox/mod.rs` proved that the
  network is cut and the home folder hidden), new user, pid, ipc, uts and network namespaces, a cleared environment, the system read-only, the
  repository bound read-only at its own path (for a linked worktree or a submodule also its git folders, read-only), `<git folder>/info` covered
  by an empty folder (its `attributes` can hide a change and its `grafts` a commit; an `info` that is a link or a file cannot be covered, so
  the check is `failed (its .git is not one KAgent runs git in)`), cpu seconds limited. Inside it git is started with the argv of `gitsafe` (no hook, no fsmonitor, no transport, no
  external diff, no text conversion, no pager) and additionally `--no-replace-objects`, `core.attributesFile=/dev/null`,
  `core.bigFileThreshold=512m`, `core.commitGraph=false` (that file can name other parents than the commits do),
  `core.packedGitLimit=1g`, `diff.default.binary=auto` (that setting in the repository's own configuration would call every file binary),
  no global or system configuration.
- **No `.gitattributes` of the repository hides a change as binary.** Two things see to it, each alone enough where it works:
  - `GIT_ATTR_SOURCE` is set to the empty tree. Git knows it since 2.41 and an older one ignores it without a word, so it is not relied on.
  - `git log`, the one call that reads content, runs in an empty folder of the sandbox, which is also its work tree (`GIT_WORK_TREE`), with
    `GIT_DIR` naming the repository's `.git` and `GIT_INDEX_FILE` a file that is not there. Git looks for `.gitattributes` in the work tree and
    then in the index, and finds none in either. This needs no particular version.

  `--text` is not used: it would print every real binary file as text, which fills the 200 MB of section 16.3 with images and archives and
  takes the count of binary changes out of the note. Git itself still tells a binary file by its content (a NUL byte near its start).
  The other calls (`ls-files`, `ls-tree`, `rev-parse`, `symbolic-ref`, `for-each-ref`) give names only, which no attribute changes; they keep the
  repository's folder and index.
- **Memory**: each git call has its own systemd user scope with at most 2 GiB (no swap) and 64 processes. Where the probe found that such a
  scope does not work, `prlimit --as` gives each process at most 4 GiB of address space instead. A git that reaches it ends, and the check
  is `failed`.
- `inventory` and the look at the top folder of a repository (`rev-parse --show-toplevel`, section 5.1) stay as in S1: hardened git, not in
  the sandbox. They read names only, never an object's content.
- **When there is no working `bwrap`, or no `prlimit` in `/usr/bin` or `/bin`, the three checks are `skipped (no sandbox on this system)`.**
  git is never run without it. The `unshare` fallback is not used: it leaves `/` writable.
- **The files are read by the daemon itself**, not in the sandbox: reading runs no code of the repository. Every read has these limits: the path
  is opened beneath the repository's folder by the kernel (`openat2` with `RESOLVE_BENEATH` and `RESOLVE_NO_SYMLINKS`), what was opened must
  be a regular file, its mode is read from that descriptor, and at most 1 MiB is read. A link on any part of the way, a `..` that leads out or
  an absolute name (a crafted index can hold them) is refused before anything is opened, so no file outside is touched. On a Linux
  without `openat2` (before 5.6) the check is `failed`.
- Only the files `git ls-files -z` names: nothing untracked, nothing ignored. More than 20,000 is `failed (too many files)`.
- Not read, and counted in the note of the run: binary files (a NUL byte), files over 1 MiB, entries that are no regular file (links,
  submodules), files that are tracked but gone. A file that is there and cannot be read makes the check `failed`.
- **A check always ends.** The files and the text of the history are judged on a blocking thread; the time limit and Stop reach the check at
  once, and that thread looks at the same flag at every file, line and hit. Git's output waits in a channel of 8 pieces of 64 KiB. A run
  that passes 1,000 findings, or 4,000 values, ends there as `failed (too many findings)`.
- A shallow clone's history is not all there: `secrets-history` is `failed`.

### 16.2 `secrets`: the tracked files

Found, each as a kind:

| Kind (as shown) | Shape |
|---|---|
| private key | a PEM `-----BEGIN ... PRIVATE KEY-----` block with key material after it (a mention of the header alone is not one) |
| known key, API key, GitHub token, GitLab token, Slack token, AWS key id, Google API key | the documented prefixes of `import/redact.rs` |
| JWT | three base64url parts, the first starting `eyJ` |
| Telegram token | the bot id, a colon, 35 characters |
| auth header | `Authorization: Bearer` or `Basic` with 8 characters or more |
| URL password | `scheme://user:password@host`; the password runs to the last `@` before a slash, white space or a quote |
| named value | a name holding `password`, `passwd`, `secret`, `token` or `api_key`, then `=`, `:` or `=>`, then a quoted value of 16 to 512 characters without a space (an escaped quote belongs to it); in a configuration file (`.env*`, `.ini`, `.conf`, `.cfg`, `.properties`, `.yml`, `.yaml`, `.toml`, `.sh`) also an unquoted one |

A **named value** counts only when its Shannon entropy is at least **3.0 bits per character** (of the bytes of the value: a random 16
characters reach about 4, `changemechangeme` 2.75, `xxxxxxxxxxxxxxxx` 0), it holds a digit or one of `!@#$%^&*+=`, it is no template
(`${VAR}`, `$VAR`, `<your-key>`, `{{key}}`, `%KEY%`, a run of `x` or stars), no path, no address, and the name does not end in `url`,
`uri`, `path`, `file`, `name`, `field`, `type`, `id`, `ref` or `endpoint`. Lockfiles (`Cargo.lock`, `package-lock.json`, `pnpm-lock.yaml`,
`yarn.lock`, `poetry.lock`, `composer.lock`, `Gemfile.lock`, `go.sum`) hold hashes: only private keys and known prefixes are looked for there.
A template is no finding of any kind.

A finding is `{file, line, kind, fingerprint}`, shown as `path:line [kind #fingerprint]`; one per file and fingerprint (the first line). The
**fingerprint** is HMAC-SHA-256 of the value with a random key of 32 bytes kept in the store (`seccheck.sqlite`, 0600, made once), cut to 16
hex characters: the same secret in two places shows as the same one, and the value cannot be looked up from it.
A stored key that is not 32 bytes is damaged: the daemon starts, `secrets` and `secrets-history` are `failed (the fingerprint key is
damaged)`, and no other key takes its place.

- Severity `high`. It is `low`, with the caveat that it looks like an example, when the path holds `test`, `fixture`, `example` or `sample`,
  or the value holds one of `example`, `sample`, `dummy`, `placeholder`, `changeme`, `change-me`, `your-`, `your_`, `fake`, `test`, or is
  exactly `password`, `secret`, `postgres`, `admin`, `root` or `pass`.
- Caveat: "Found by its shape. It may be an example or already changed."
- Fix: "Change this key or password where it is used first, then take it out of the code. Removing the line does not help: the history keeps it."

**The value never leaves the scanner** (T-09). It exists in memory while the check runs and is not stored, logged, audited, shown, given to a
model or printed by a test. **The evidence holds no text of the line**: it is the place, then the name the value is given to when it stands
directly before it (`[A-Za-z0-9_.-]`, at most 64 characters, a longer one is left out whole) and the marker `[secret: <kind>]`:
`DB_PASSWORD = [secret: named value]`. The user of an address is no such name: it can be the key itself.

Every value the run found is also replaced by `[secret]` in every name (a path, an asset, the name before a value). All places are found
first and replaced together, so of two values with the same beginning no tail is left. A value under 8 characters takes the whole part of the
path with it; one under 4, or a short example word (`test`, `root`), is in most paths by chance, so only a part that is exactly the value is
replaced. A name is one clean line (`net/guard/clean.rs`): no line break, escape byte or bidirectional character reaches the place or the
evidence, and it is masked again after the cleaning.
The redaction of the evidence store keeps these markers: only a marker of a known kind, whole, is set aside, and everything else is judged.

### 16.3 `secrets-history`: what was added in the history

The same patterns over the added lines of `git log --all -p --root --no-color --no-renames --no-decorate --no-notes --unified=0
--inter-hunk-context=0 --diff-merges=dense-combined --src-prefix=a/ --dst-prefix=b/ -O/dev/null --format=%x01%H` (the flags of `gitsafe`
on top), read as a stream. In a merge only lines that neither side had are added lines. Commit messages are not read, nor commits that no
ref and no `HEAD` reaches. A repository with SHA-256 object names is read in the same way (the empty tree has another name there).

- At most **200 MB** of patch text; more, or 120 s, is `failed`, never a partial clean result. A line over 1 MiB is cut and counted; a path over 16 KiB as git writes it is `failed`.
- A finding is `path:line (commit <12 hex>) [kind #fingerprint]`, one per path and fingerprint, naming the oldest commit that added it.
- A value that is **also in the current files** (same fingerprint) is the finding of `secrets`; the history check does not count it a second
  time: it is stored as `info`, titled "a secret in the history that is also in the current files".
- Caveat as above. Fix: "Change this key or password where it is used. The history keeps it until then: deleting the file or the line
  does not take it back."

### 16.4 `files`: unsafe files and settings

By reading tracked files only, fixed line patterns; no code of the project and no package manager runs. One finding per file and rule, at
its first line. The evidence is the path and line, never content.

| Rule | Found when | Severity |
|---|---|---|
| key file tracked | the name is `.env`, `id_rsa`, `id_ed25519`, `serviceAccountKey.json` or ends in `.pem`, `.jks`, `.p12` (the rule `inventory` had) | medium |
| key file open on disk | such a file but `.env` can be read by group or others | low |
| conflict markers | `.gitignore` holds `<<<<<<<` or `>>>>>>>` lines | medium |
| image not pinned | `FROM` of a Dockerfile or `image:` of a `docker-compose*` or `compose*` `.yml`/`.yaml` with no tag or `latest` (a digest, a variable, `scratch` and an earlier stage are fine) | low |
| docker socket mounted | a compose file names `/var/run/docker.sock` | high |
| privileged container | a compose file has `privileged: true` | high |
| debug on in production | `DEBUG = True` or `debug: true` in a file whose name has the part `prod` or `production` | medium |
| any host allowed | `ALLOWED_HOSTS = ['*']` | medium |
| every proxy trusted | `trust proxy` or `trustProxy` set to `true` | low |
| any origin with credentials | in one file an origin `*` and credentials `true` | medium |

Lines that are comments are not judged, nor `.md`, `.txt` and `.rst` files for the settings rules.

### 16.5 Stored and said

As section 8: the id hashes the target, the check and the path with the fingerprint or the rule (never a value); a complete run fixes what it
no longer sees. A tracked file that was not read this time (it became binary or over 1 MiB, it is missing from the working tree, as in a
sparse checkout or after an `rm` without `git rm`, or a link or something else that is no regular file stands in its place) is not seen and
not gone: what `secrets` found in it, and what the line rules of `files` found (for a missing or replaced one also the finding about the
mode of a key file), stays as it is, and its caveat says "Not read this time" until a run reads the file again. A file that left git is not
in the list of tracked files any more: what was found in it is fixed. The note of a run holds counts only. The self test (section 10) has a positive and a negative fixture for each of the three.

### 16.6 Tests

A made-up secret is planted in a temporary repository (a tracked file, and an old commit that a later one removed). It is found, and then its
value is searched for in the store's files, the evidence folder, the audit records, the route answers, the tool's answers for a local and a
cloud model and the run's note: no hit anywhere. Also: the fingerprint is the same in two runs and differs for another store key; a hostile
repository (names with a newline and escape bytes, a 2 GiB sparse file, links to `/etc/passwd` and the home, `.gitattributes` with textconv
and filter, `.git/config` with `core.pager`, `diff.external` and `core.fsmonitor`) runs no program; `*.py -diff` alone, in the top folder or a
lower one, hides nothing in the history, nor does `diff.default.binary`, and a real binary file is still counted as one; a check over a limit is `failed` and fixes
nothing; Stop ends it; no sandbox is `skipped` and no git is started.

### 16.7 Not built: vulnerable packages

The next part checks the lock files against a database of known weaknesses without the network. It needs two things the owner must install,
and KAgent installs neither: the program `osv-scanner` and its offline database (made with `osv-scanner --offline-vulnerabilities
--download-offline-databases`, to be confirmed against the program's documentation when the part is built).

### 16.8 Limits

- A secret of no known shape, under another name, encoded, split over lines, in a binary or a file over 1 MiB, is missed.
- The patterns judge text: an example can be listed as a secret, and a real one as an example (by its path).
- Without a systemd user scope the memory limit counts address space of each process, not what the call uses in all.
- A repository can change while it is read.
- A file that became binary or over 1 MiB keeps its old findings open, and nothing closes them but a run that can read it, or the file
  leaving git; the owner can accept them.

## 17. The check of a site (S3; security work)

Three checks of the table, for targets of kind `site`, version 1, written in Rust with no outside scanner. They are the first part of KAgent
that sends requests to a machine on the internet for a check. Started by the owner's click or the tool like every check (section 7); no
schedule starts them. The rules of the core hold: a proven target, one run per target, 120 s a check, the audit record first.

### 17.1 Hard rules

| Rule | What it says |
|---|---|
| R1 | Requests go only to the host of a registered target whose proof holds at the time of the run (section 5.2), on port 443 and, for the one plain request of `headers`, port 80. The name is resolved once for the run, every address is judged by the rule of section 5.2 (one refused address refuses the name), and every connection of the run goes to those addresses. A redirect is never followed, to any host or path: it is a fact of the answer |
| R2 | Only `GET` and `HEAD`, no body, no query string, no cookie, no credential, no `Authorization`. The User-Agent is `kagent-security-check`. No proxy of the environment. No script is run, no form sent, nobody logs in |
| R3 | A budget per run and target: at most 60 requests (a TLS handshake counts as one), at most 2 at a time, at least 500 ms between the starts of two requests to one address (the first pinned one, so two targets on one machine share the rate), also across runs; 10 s a request; 120 s a check; 256 KiB read per answer and the rest dropped; the HTTP library limits the headers of an answer to about 400 KiB and 100 headers, and more ends the check `failed` ("the answer's headers are too large"). A request over the budget, a request that fails or takes too long ends the check as `failed` with its reason, never as a clean `ran`; what was found until then is kept, and nothing is marked `fixed`. At the 120 s limit of a check it ends `failed` and its findings of that run are not kept: a failed check changes no finding |
| R4 | Of an answer only the status, the header names, the values of the headers of section 17.2, the names and flags of its cookies, the announced length, the content type and whether a fixed type marker matched leave the fetcher. A body is never stored, logged, audited, shown or given to a model. The value of a cookie is never read out of its header |
| R5 | Every string from the site (header values, cookie names, certificate names, the host of a redirect) is cleaned to one line with no control, bidirectional or hidden character and cut, before it is stored or shown, and stands under the fence of section 10 when a model reads it. It is data, never an instruction |
| R6 | The checks are started like every check: the owner's click or a card, the audit record first, never unattended, never from a model alone, never against a target without a valid proof. No route and no tool input carries a host or an address: only the id of a registered target |
| R7 | Nothing here tries a password, a known exploit, a path with an attack string, a port scan or a request that could change state. That is S5, which is not built |

Stop on pushback (T-15): an answer of 403 or 429, or one with `cf-mitigated: challenge`, counts. After 5 in a row the time between two requests
doubles; after 20 in a row the check stops and is `failed (the site pushed back)`.

One fetcher (`seccheck/site_fetch.rs`) opens every connection of these checks, so R1 to R5 and T-15 hold in one place; a test reads the
source and fails when another file of the site checks opens one.

### 17.2 What is kept of an answer

The header values that are read: `strict-transport-security`, `content-security-policy`, `x-frame-options`, `x-content-type-options`,
`referrer-policy`, `server`, `x-powered-by`, `location`, `access-control-allow-origin`, `access-control-allow-credentials`,
`cf-mitigated`. Each is cut at 2,000 characters for judging (`content-security-policy` at 16,000) and at 200 where it is written into a finding's evidence. At most 30 cookies of an
answer. An answer with more than 100 headers, or more than about 400 KiB of them, is not read at all (R3).

### 17.3 `tls`: the certificate and TLS

Two handshakes, one offering only TLS 1.3 and one only TLS 1.2. Nothing is sent after a handshake.

| Found when | Severity |
|---|---|
| the certificate has ended, or ends within 7 days | high |
| it ends within 30 days | medium |
| it is not valid yet | high |
| its names do not cover the host | high |
| it is signed by itself | high |
| no chain to a trusted root (when not signed by itself) | high |
| TLS 1.3 is not accepted | low |

- The roots are those the daemon's HTTP client trusts (the web PKI list). The chain is judged at a time when the certificate itself is valid, so
  an ended certificate is named once, as ended. Revocation is not looked at.
- **Old versions are not checked.** The TLS library of the workspace speaks 1.2 and 1.3 only, so SSL 3, TLS 1.0 and TLS 1.1 cannot be asked
  for. The note of the run says "old TLS versions: not checked", and no second TLS library is added.
- A version counts as **not accepted** only when the server says so: a `protocol_version` or `handshake_failure` alert, or an answer the
  TLS library calls incompatible. A dropped or reset connection, silence or anything else ends the check `failed`.
- When neither version is accepted the check is `failed`.

### 17.4 `headers`: headers, cookies, redirects

Three requests: `GET /` over https; the same with the header `Origin: https://kagent-check.invalid`; `GET /` over plain http on port 80.
No body is read.

| Found when | Severity |
|---|---|
| no `Strict-Transport-Security` | medium |
| its `max-age` is under 180 days (15,552,000 s) | low |
| no `Content-Security-Policy` | medium |
| the policy has `'unsafe-inline'`, `'unsafe-eval'` or a bare `*` in `default-src`, `script-src` or `object-src`; `'unsafe-inline'` does not count when the same directive has a nonce, a hash or `'strict-dynamic'` | low |
| framing is not kept out: there is no `frame-ancestors` without `*`, and, where the policy has no `frame-ancestors`, no `X-Frame-Options` of `DENY` or `SAMEORIGIN` (a browser that reads `frame-ancestors` does not read `X-Frame-Options`) | medium |
| `X-Content-Type-Options` is not `nosniff` | low |
| no `Referrer-Policy`, or `unsafe-url` | low |
| `Server` or `X-Powered-By` names a version | low |
| a cookie without `Secure` | medium |
| a cookie without `HttpOnly`, or without `SameSite` | low |
| the foreign origin is allowed (reflected) together with `Access-Control-Allow-Credentials: true` | high |
| `*` together with credentials: browsers refuse the pair, and the finding says so | low |
| the foreign origin is allowed without credentials | low |
| plain http answers without a redirect to https | medium |
| plain http redirects to https on another host | info |

- The finding of a missing HSTS says that a parent domain's `includeSubDomains` is not seen.
- A port 80 that refuses the connection is no finding (the note says so). A port 80 that does not answer in time, or fails in any
  other way, ends the check `failed`.
- An answer with status 403, 429 or 500 and higher, or with `cf-mitigated: challenge`, is not the page: this holds for each of the
  three answers. Nothing is judged on it, and the check is `failed`, saying which answer could not be judged. The same when `/`
  answers the foreign origin, and only it, with a redirect to another host.
- When `/` answers with a redirect, the headers of a page (policy, framing, content type, referrer) cannot be judged, because the redirect is
  not followed (R1). The rest is judged and the check is `failed`, saying so.
- One finding per rule, per cookie name for the cookie rules. The evidence is the request, the status and the header value; never a cookie's value.

### 17.5 `public-files`: files a site must not serve

First one `GET` of a random path, to learn how the site answers what does not exist. Then one request per row of a fixed table in code
(`seccheck/site_files.rs`); no path comes from anywhere else and nothing is guessed from an answer. A row is a hit only when the answer is
200 **and** the start of the content matches the row's type marker, and the answer to the random path does not match that same marker. So a
site that answers 200 with one page to everything gives no finding. The content is tested in the fetcher's memory and dropped (R4).

| Path | Marker | Severity | Why a `GET` changes nothing |
|---|---|---|---|
| `/.env` | a `NAME=` line, not a page | high | a file the server reads; nothing runs |
| `/.git/HEAD` | begins `ref:`, or 40 hex characters | high | a file the server reads |
| `/.git/config` | a `[core]` line | high | a file the server reads |
| `/.svn/entries` | a format number on the first line, or `wc-entries` | medium | a file the server reads |
| `/.DS_Store` | the file's magic bytes | low | a file the server reads |
| `/backup.zip` | begins `PK` | high | a file the server reads; at most 256 KiB of it is read |
| `/backup.sql`, `/dump.sql` | SQL statements or a dump's heading, not a page | high | a file the server reads; no SQL is run |
| `/db.sqlite3` | the SQLite magic bytes | high | a file the server reads; no database is opened |
| `/config.php.bak`, `/wp-config.php.bak` | begins `<?php` | high | a copy that does not end in `.php` is sent as text; a configuration only sets values |
| `/.htpasswd` | a `user:hash` line | high | a file the server reads |
| `/server-status`, `/server-info` | Apache's heading | medium | Apache documents both as pages that only report; no query string is sent, so no refresh or other option is |
| `/phpinfo.php` | `phpinfo()` and `PHP Version` | medium | by convention a script that only calls `phpinfo()`, which prints the settings |
| `/actuator/env` | JSON with `propertySources` | high | Spring Boot documents `GET` as reading the properties; changing one takes `POST` or `DELETE` |
| `/actuator` | JSON that contains `"heapdump"`: the heap dump endpoint is listed as public | high | the discovery page of Spring Boot: a list of links, no endpoint of it is run |
| `/.aws/credentials` | `aws_access_key_id` | high | a file the server reads |
| `/id_rsa` | a private key block | high | a file the server reads |
| `/docker-compose.yml` | a `services:` line | medium | a file the server reads |
| `/.npmrc` | a `registry=` or `_authToken=` line | medium | a file the server reads |
| `/composer.lock` | JSON with `content-hash` | low | a file the server reads |
| `/metrics` | `# HELP` and `# TYPE` lines | low | the Prometheus exposition format: a scrape reads the counters |

A path stands in the table only when it is known why asking for it changes nothing. `/actuator/heapdump` is never asked: a `GET` of it
makes the application write a heap dump. `/debug` is not asked either: no program says what answers there, so nothing can be said about
what a `GET` of it does. A web server writes each request to its log, as for any visitor.

`/.well-known/security.txt` is the file that SHOULD exist: one `HEAD`, which asks for the headers of a file only; a 404 or 410 is an `info` finding. Any other answer is no finding.

A row is **not judged** when its answer is 429, 500 or higher, a challenge (`cf-mitigated: challenge`) or a redirect to a host other
than the target's, and also when its answer would be a hit but the answer to the random path matches the same marker: the site answers
any path alike, so nothing is known about this one. A plain 403, and a redirect on the same host, are "not public". A row that was not judged fixes no older finding of
it. The check is `failed` at its end when the random path was not judged, when more than half of the rows were not judged, or when any
answer was 429 or 500 and higher. When an answer redirected to another host the reason is "the site redirects to <host>: register
that name as a target", and the host is an asset that is never asked. A status is judged alone nowhere.

### 17.6 Not built: DNS records

CAA, SPF, DMARC and a CNAME that leads to a name that does not resolve need a client that can ask a resolver for those record types. The
workspace has none in `Cargo.lock`, and KAgent does not shell out for it. A later part (`dns`) needs such a crate, chosen then. Until then
`report` keeps the DNS records under "Not checked".

### 17.7 Self test and tests

`selftest` runs each of the three against answers built in code (no network): one that must be found and one that must not.

The tests speak to servers on 127.0.0.1 started by the test, on ports 8881 to 8889, with certificates made in the test. In a test build the
fetcher connects to loopback only, whatever else it is told. One test per rule R1 to R7: a redirect is not followed; a target whose proof is
gone is refused and the server counts nothing; a private address is refused; request 61 is never sent; two requests are spaced; a slow
server ends the check `failed`; a 10 MiB body is read to 256 KiB; the server sees only GET and HEAD, the fixed User-Agent, no cookie, no
credential, no body; a planted body marker and cookie value are in no store file, evidence, audit record, route or tool answer; hostile
header values and certificate names arrive cleaned.

### 17.8 Not verified, and known limits

- No real site was asked, at any time. The owner alone can try the three checks on a proven site of theirs.
- The markers are written from the documentation of each program (from documentation, not recorded).
- A CDN is not detected (T-05): the origin behind it is a target of its own.
- Only the answer of `/` is judged for headers; another page of the site can differ. A redirect on `/` leaves the page headers unjudged.
- No redirect is followed, also not one on the same host. So a site whose `/` redirects to `/login` shows `headers` as `failed`, and
  there is no other name for the owner to register. A later part may follow one redirect on the same host.
- A certificate is judged with the roots the daemon trusts, not those of a visitor's browser; revocation is not looked at.
- A proof older than a day is read again with the normal certificate checks, so a site whose certificate is not accepted is refused as
  `not_proven` and `tls` cannot report the fault; the proof rule is not loosened for it. The refusal says: "The proof could not be read
  again because the certificate is not accepted: <reason>. Fix the certificate or renew the proof." The reason is one of fixed words.
  `tls` reports a bad certificate only within a day of a proof that was read.

## 18. The server check over the owner's ssh (S4; security work)

For a target of kind `server`. KAgent uses the owner's own ssh config, keys and agent, sends a fixed script of reads and judges what comes
back. Three dangers decide every rule here: nothing but the fixed reads may travel over the owner's identity; what the server prints is
hostile data; a check never changes the server and never uses `sudo`.

### 18.1 Rules

- **V1, one fixed command line.** Made in one function. The only variable is the alias of the registered target, checked again there (section
  5.3) and placed after `--`: `ssh -T -o BatchMode=yes -o StrictHostKeyChecking=yes -o ForwardAgent=no -o ForwardX11=no
  -o ClearAllForwardings=yes -o PermitLocalCommand=no -o ControlMaster=no -o ControlPath=none -o RequestTTY=no -o RemoteCommand=none
  -o ConnectTimeout=10 -o ServerAliveInterval=15 -o ServerAliveCountMax=2 -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no
  -o NumberOfPasswordPrompts=0 -o UpdateHostKeys=no -o ForkAfterAuthentication=no -o SessionType=default -o StdinNull=no
  -o Tunnel=no -o GSSAPIDelegateCredentials=no -o AddKeysToAgent=no -o VerifyHostKeyDNS=no -o LogLevel=ERROR -- <alias> sh`.
  `ForkAfterAuthentication`, `SessionType` and `StdinNull` need OpenSSH 8.7 or newer: an ssh that answers "Bad configuration option" about
  the command line ends the check `failed (this ssh is older than 8.7)`. The script goes over stdin.
  These options are for the target only: a `ProxyJump` host of the owner's config is reached by an ssh of its own that does not get them.
  So the promise is "KAgent never accepts or adds a host key for the target". `ProxyCommand`, `Match exec`, `Include`, `SetEnv`,
  `IdentityAgent` and `UserKnownHostsFile` of the owner's ssh config are the owner's own configuration and apply. KAgent never accepts or
  adds a host key for the target: an unknown one is `failed (the host key is not known: connect once yourself with ssh)`.
- **V2, a cleared environment**: `HOME`, `USER` and `SSH_AUTH_SOCK` as the daemon has them (the runner holds no other name of the daemon's
  environment), `PATH=/usr/local/bin:/usr/bin:/bin`, `LANG=C`,
  nothing else. No terminal, so no password or passphrase can be asked.
- **V3, a constant script**, one file of the source, made of a table of rows `{id, command}`. No row holds `sudo`, `su`, a redirect to a
  file, `rm`, `mv`, `cp`, `chmod`, `chown`, `kill`, `systemctl` with anything but `--failed` or `is-active`, a package manager verb other than
  the two reads of row `apt` and `dnf`, `curl`, `wget` or `nc`. A source scan proves it, and that nothing is formatted into the script. Each
  The two reads of `apt` and `dnf` write no cache: `apt-get -s` with `Dir::Cache::pkgcache=` and `Dir::Cache::srcpkgcache=` empty (it
  writes its cache files otherwise, when it can), `dnf -C`. `apt-get` is asked for `upgrade --with-new-pkgs`, so a security update that
  brings a new package (a kernel) is counted. `docker` is asked only when `/var/run/docker.pid` exists, so a stopped daemon is not started
  through `docker.socket`, and only at `-H unix:///var/run/docker.sock`, so the server's `DOCKER_HOST` or context cannot send the request
  to another host; a docker that does not run is "not checked (docker is not running)", not clean and not a finding. Every row reads from
  `/dev/null`, so no program takes a part of the script. A test holds the SHA-256 of the script next to its version: a change of the
  script fails it until both are changed. Each
  run has a random token of 32 hex characters; every row's output stands between lines that hold it, so text a server program prints cannot
  fake the start or end of a row. The token is never an argument and is not formatted into the script: it is the one line `T=<token>` sent
  on stdin before the constant script. (A `read -r T` in the script would not work: `dash`, the `sh` of Debian and Ubuntu, reads ahead on a
  pipe.)
- **V4, limits**: per run and target at most one proof connection and one check connection; 60 s for each; every row under `timeout 5` where
  the server has `timeout`; 1 MiB of output read, more is `failed`, never a partial clean; 200 KiB a row. Stop and the time limit kill ssh
  and what it started. A row says why it was not read by its exit status: 124 and 143 (BusyBox `timeout`) "took too long"; 77 what that row
  lacks ("needs root"; "stat or find is not there" for the rows of secret files, sites and logs, which begin by asking for the program;
  "docker is not running"); 65 of the two rows that search folders (`nginx-keys`, `envs`: `find` ended with 1, as it does on a folder the
  login may not search) "some folders could not be searched": what the row did list is judged, the part is unread and no older finding of
  the row turns fixed, also one in a folder that was searched; any other status "the read failed". `envs` searches only those of `/srv`,
  `/opt` and `/var/www` that exist. Every list that is cut (50 findings of a kind, the 200 lines of a searching
  row) is "not checked (too many to list)"; more than 1,000 findings end the check `failed`. A `secrets` row without a line, and a server
  without an sshd config, are not checked. A row that is missing, cut or ended with a failure is **not checked**, with the command for the owner to run, never
  clean: what an earlier run found there stays, marked "Not read this time". A check none of whose rows answered is `failed`.
- **V5, little is kept**: counts, unit names, ports and the first word of a program's name, values of a fixed list of sshd options, file
  modes, owners, names, sizes and dates. Never the content of a secret file, a key, a hash, an environment, a command line or a log line.
  Every kept string is cleaned and capped, and fenced as untrusted for a model. This is about the six checks: the attack signs of section 19,
  switched on per server, do read log lines; they are judged in memory and never kept.
- **V6, the owner's click** only, with the card, audit and refusals of sections 7 and 10; never unattended, never a model alone (the one
  unattended use of this connection is section 19, two constant reads for a server the owner switched on); only a
  registered server target with a valid proof. No route or tool input carries a host, user, command or option. The audit record names the
  target, the script's version and the row ids, never output.
- **V7**: ssh is `/usr/bin/ssh`, `/bin/ssh` or `/usr/local/bin/ssh`. With none the checks are `skipped (ssh is not installed)`.

### 18.2 The proof

Verify (the owner's click) opens one connection with the command line of V1 and a second constant script that only reads at most 200 bytes of
`~/.kagent-check` (`head -c 200`). The daemon compares it with `kagent-check=<token>` in constant time. The content is hostile: it is never
shown, stored or logged; the answer is "matches" or "does not match". Before a run, a proof older than 24 hours is read again on its own
connection; when that fails, the run is refused and the check script is not sent. Stop during that read ends it: ssh is killed, the run is
refused as `stopped` and the proof is not judged. The run is listed while the read goes on (section 7). An alias pointed at another machine in the ssh config is
noticed by the next such read, so within a day.

### 18.3 The checks

Six checks of the table, version 1. Each rule is a function with a fixture it must find and one it must not.

| id | title | found | severity |
|---|---|---|---|
| `server-listen` | What listens on the server | on an address reachable from outside (every address, or a public one): a port of databases, caches, queues and admin interfaces (1433, 2375, 2379, 3306, 5432, 5601, 5672, 6379, 9042, 9092, 9200, 11211, 15672, 27017) | high |
| | | any other port on such an address | info |
| `server-ssh` | How ssh is set on the server | `PermitRootLogin yes`, `PasswordAuthentication yes` (also when not set: the default), `PermitEmptyPasswords yes` | high for the empty one, else medium |
| | | `X11Forwarding yes`; protocol 1; a weak `KexAlgorithms` or `Ciphers` of a fixed list | low; high; medium |
| `server-updates` | Pending updates | security updates waiting (apt, dnf) | medium |
| | | a restart is waiting; package lists older than 14 days | low |
| `server-services` | Services, firewall and containers | a failed unit | low |
| | | no firewall seen to be active | medium |
| | | a container port of the list above published on every address | high |
| `server-files` | Secret files and disk | a secret file readable by everyone or writable by group or others (`authorized_keys`: writable only) | high for keys and `/etc/shadow`, else medium |
| | | a disk over 90 percent full; an nginx site file writable by everyone | medium |
| `server-logs` | Do the logs reach back | login or web logs that reach back fewer than 30 days, or none | low |

None of the six reads a log line. Log lines leave the server only in a pass of section 19, when the owner switched it on for that server.

`KbdInteractiveAuthentication` (or its old name `ChallengeResponseAuthentication`; not set means yes) with `UsePAM yes` while
`PasswordAuthentication no` is medium: "passwords are still accepted through keyboard-interactive", with the caveat that it depends on the
PAM setup. A published port range of docker (`0.0.0.0:5671-5672->5671-5672/tcp`) is read port by port; a line that cannot be parsed is not
checked. A restart is waiting when the system marks it, or when an installed kernel is greater (by the numbers of its version) than the one
that runs; versions that are not told are not checked. With `sshd -T` the note also says how many `Match` blocks were not judged. Only the
include of exactly the `sshd_config.d/*.conf` glob is followed: any other `Include` (a second pattern, one inside a drop-in) is not checked.

No firewall is said to be seen only when the reads that could see one answered: a `firewall-units`, `ufw` or `nft` row that timed out or
failed is not checked and gives no such finding (`ufw` and `nft` answering root only leaves the three services to tell).

`sshd -T` needs root on most systems; then the config files are read (`sshd_config` and `sshd_config.d/*.conf`, the first value wins, `Match`
blocks are not judged, which the note says). pacman has no list of security updates: not judged, and said. nginx: only which site files exist
and their modes; their content is not read (**nginx settings are a later part**). No package list is ever refreshed.

### 18.4 Tests and limits

No network and no real ssh: a fake program records its arguments, environment and stdin and prints a canned answer, with a temporary `HOME`.
The samples of Debian and Ubuntu, Fedora and Arch are written from documentation, not recorded.

- Not verified: any real server, real ssh, the real output of each program on each distribution.
- A firewall in front of the server, or at its provider, is not seen. A port that listens may be blocked by a firewall.
- A server that is already taken over can answer what it likes.
- Folders the ssh user cannot open are not searched. On a server with such a folder within reach of a search (a root-only folder under
  `/opt` or `/etc/nginx`), findings of that row do not turn fixed by themselves.
- A shell startup file that prints to a non-interactive ssh spoils the proof (it then does not match).
- A `ProxyJump` host of the owner's config is connected to with the owner's own options for it, not those of V1.

## 19. Attack signs from a server's logs (S6, first part; security work)

For a server target the owner switched on, KAgent reads the new lines of its login log and its web access log about every 5 minutes, turns
each line into a few fixed fields, judges them with six rules (and a seventh for decoy paths, section 19.8) and raises a KAgent alert (`alerts.md` section 7). It never blocks, never
changes the server and keeps no log line. This is the one unattended use of the owner's ssh identity. Four dangers decide the rules: only
constant reads may travel; log lines are written by the attacker and are hostile data; a wrong alert blames a person; memory and load.

### 19.1 Rules

- **G1, switched on per server.** `settings.seccheck.signs` (config.md section 38) names the servers and the trusted addresses. Empty by
  default: nothing is read. Only the owner changes it (`PUT /api/settings`); no model tool changes it, the `settings` tool does not show
  it, a paired phone needs a Step-up (section 22) and the note a running turn gets about a changed setting shows no value of it. It is kept in `settings.json`,
  which is write-protected but not read-protected: the file and shell tools can read it, so a model can learn which servers are watched and
  which addresses are trusted. It cannot change them. A target that is not of kind
  `server`, not on the list or not proven is never read: the entry stays and the page says why. `seccheck.enabled = false` (also: the section
  was changed outside KAgent) stops every read. Switching a server off forgets where its logs were read up to.
- **G2, two constant reads** of the logs, and the server's time. A second constant script with its own version, pinned by hash and held to
  the same forbidden words as the check script (section 19.2). No other path, unit or rotated file, no `sudo`.
- **G3, the cursor** (section 19.2), in `seccheck.sqlite`, never in the settings. The first pass after switching on judges nothing.
- **G4, one connection** per server and pass, at most one pass per server in 5 minutes, servers one after another, never two ssh children of
  this feature at once. The loop waits with `power::pace_idle` (consumer `server_signs`), so idle or on battery the passes are up to 4 times
  apart, and the first pass is not before the periodic start delay. A proof older than 24 hours is read again as before a run (section 18.2,
  the same code); not proven means no read. A pass takes the target's run slot, so a pass and a run of one server never overlap. Before each
  pass an audit record (target, script version, rows) is written and on the disk; when it cannot be written nothing is read. After 3 failed
  passes in a row the wait for that server is 1 hour and one alert `srv-signs-unread` (info) gives the fixed reason; a success resets it.
  An unknown host key, a missing ssh or a refused login leads to nothing else.
- **G5, fixed fields, then the line is gone** (section 19.3). The parser's result holds no text.
- **G6, what an alert holds**: the rule id, the server's label, a source address as parsed, counts, the window's start and end, status
  numbers, names of path classes and ATT&CK ids. Never a byte of a log line. Titles and causes are fixed sentences with those values.
- **G7, fairness.** A source on the trusted list never alerts. For a server marked "behind a proxy" the web rules are not judged (the log
  holds the proxy's address), but for decoy paths (section 19.8), which are told without a source; the login rules stay. A private, loopback or link-local source (also carrier-grade NAT and unique-local) is judged like any other and its alert says "an
  address inside your network". A trusted network is at least /8 (IPv4) or /16 (IPv6): a wider one would silence attacks from anyone. An
  IPv4-mapped entry (`::ffff:10.0.0.0/104`) is the IPv4 network. One alert per rule, server and source in an hour. No rule proposes a change.
  An IPv6 source is its /64 everywhere: in the window, against the trusted list (an entry covers at least the whole /64), in the cooldown and
  in the alert, which shows `2001:db8:1:2::/64`.
- **G7a, a cap on alerts.** A pass of one server raises at most 5 alerts, the highest severity first, then one `srv-signs-more` (review) with a
  fixed sentence and the number of further sources. A source that was only counted stays free to be told by a later pass. Decoy alerts
  (section 19.8) are apart: they take none of these 5 places and are not cut by this cap; at most 20 addresses per server and hour are told
  one by one.
- **G8, caps**, in memory only, per server: the events of the last 10 minutes, at most 20,000 events and 5,000 sources. Over a cap the oldest
  go, the page says how many, and such a pass is not said to be clean. Nothing of the window is stored: a restart of the daemon empties it,
  so a restart can hide a slow attack for 10 minutes.

### 19.2 The reads and the cursor

The connection is that of section 18.1 (V1, V2, V7; at most 60 s, 1 MiB). On stdin go three assignment lines and the constant script: `T`
(the run's token, as for a check), `S` (seconds since 1970) and `O` (a byte position, 1 for the first byte). `S` and `O` are made from
numbers by one function; no text reaches them.

| Row | What it runs | "Needs rights" when |
|---|---|---|
| `auth` | `journalctl -q --no-pager -o short-iso -t sshd -t sshd-session --since "@$S"`, cut to 256 KiB (OpenSSH 9.8 and newer log logins as `sshd-session`) | the login is not root and in none of the groups `adm`, `systemd-journal`, `wheel` (journalctl would answer nothing) |
| `access` | `stat -L -c '%i %s'` of `/var/log/nginx/access.log`, then, unless `O` is past that size, `tail -c "+$O"` of it, cut to 512 KiB. A link is followed; what is not a regular file is not opened | the folder or the file cannot be read |
| `clock` | `date +%s`, asked after the reads | - |

A pipe ends with the status of `head`, so each reader's own status is printed on a line with the token after its data. A read under the cap
without that line, or with a status other than 0, is failed; a web read under the cap that did not reach the size `stat` said is "not
everything could be read". A size over 999,999,999,999,999 is a failed read.

A first pass has no position yet and sends 999,999,999,999,999 as `O`, past the end of any file, to take only the size. `tail` is not started
for an `O` past the size: there is nothing to read there, and a file system may refuse the position itself (ext4 refuses one past 16 TiB, so
such a `tail` fails; tmpfs does not). The row keeps its form: the size line, no data, and the status line with 0. Lines written between
`stat` and the end of such a pass are left for the next one.

A row that needs rights is said on the page with the command the owner could run on the server (`usermod -aG`); KAgent never runs it.

Kept per server: for the web log the file's inode and how many bytes were read; for the journal the time of the last line read and how many
lines of that second were taken. The first pass takes only the size and the time: nothing written before the owner's click is judged. A
changed inode, or a file smaller than what was read, starts at the first byte of the new file and the pass says "the log was rotated: lines
between the passes may be missing". A last line without its end is not judged and stays for the next pass. When a read is full and the end
was not reached, the next pass goes on from there and the state says "behind"; behind three passes in a row, the position jumps to the end
and the state says what was skipped.
The server's time decides what is new: the first look takes it as the position in the login log, the position is never moved past it, and
a line stamped more than 120 s after it is not judged (the pass says how many) and does not move anything. A pass without a time is failed.

A pass in which neither log was read is a failed pass, like a connection that did not come up. A log that was read before and is
unreadable 3 passes in a row, while the other is still read, is one `srv-signs-unread` (info) naming the log. Switching a server off,
removing it or switching the feature off stops a pass that is going on: nothing else is sent, ssh is killed and nothing is stored.

### 19.3 Lines into fields

- A login line of sshd (`short-iso`): time, outcome (failed, accepted, invalid user), source address, and a 64-bit keyed hash of the account
  name (the key is made at daemon start and held in memory only). The name is dropped. The address is the one sshd writes after the account;
  a `publickey` line with more than one ` from ` is not read, as its account or key name could claim an address. A link-local address loses
  its interface (`fe80::1%eth0` is `fe80::1`). "Connection closed by authenticating user" counts as a failed login too (a key-only server
  writes nothing else of a refused key); where "Failed", "Invalid user" and "Connection closed" lines stand beside each other, the kind
  with the most lines is the count, so one try is not counted twice. Other sshd lines are ignored.
- A web line, nginx `combined` only: time, peer address, method (`GET HEAD POST PUT DELETE OPTIONS PATCH`, else `other`), status, bytes and
  a **path class**: `sensitive` (the paths of the site check, section 17.5, and a short list of admin and configuration probes), `login` (a
  short list of path ends), `numbered` (the last segment is digits: the number and a keyed hash of the path before it), `listing` (an
  Apache listing sort query, or a path other than `/` that ends in `/` and was answered 403 or 404; a page view is none), `decoy` (one of the
  server's decoy paths, section 19.8; looked at before every other class), `other`. Path, query, referrer and user agent are dropped.
- Of a web line over 8 KiB (nginx writes each non-ASCII byte of the referrer and agent as `\xNN`) the address, time, request and status are
  read and the rest up to the line's end is not looked at: a long line does not hide its sender.
- A line that does not fit is counted as not understood and dropped. When more than half of a pass's web lines of at most 8 KiB are not
  understood, the pass says "most lines of the web log are not in the combined format"; the lines that did parse are judged all the same.

### 19.4 The rules

Thresholds are constants of one table in code. The ATT&CK ids are our mapping, not MITRE's (names read on 2026-12-30, content v20.2).

| id | A source (an address) that, in the window | window | threshold | severity | ATT&CK |
|---|---|---|---|---|---|
| `srv-probe-burst` | asks for `sensitive` paths or gets 404 | 5 min | 30 requests | review | T1595.003 |
| `srv-login-spray` | fails for many accounts (high); or one account fails from many sources (review: every server with a `root` sees this) | 10 min | 8 | high or review | T1110.003 |
| `srv-login-after-failures` | logs in after many failures | 10 min | 10 failures | high | T1110, T1078 |
| `srv-object-walk` | asks for numbered paths under one path, numbers within 200 of each other, more than half answered 401, 403 or 404 | 5 min | 20 paths | high | T1190 |
| `srv-multi-stage` | shows 3 of 4 stages, probing one of them: looking (5 `other` GETs answered 200), listing (3 `listing`), probing (5 `sensitive`), logging in (3 refused `login` POSTs, 401, 403 or 429, or 3 failed ssh logins) | 10 min | 3 stages | high | T1595, T1110 |
| `srv-persists-after-refusal` | goes on after 20 answers of 401, 403 or 429 | 10 min | 20 more requests | review | T1595 |
| `srv-decoy-touch` | asks for a decoy path of this server (section 19.8) | 10 min | 1 request | high | T1595 |

The table of ATT&CK names: T1595 Active Scanning, T1595.003 Wordlist Scanning, T1110 Brute Force, T1110.003 Password Spraying, T1078 Valid
Accounts, T1190 Exploit Public-Facing Application.

### 19.5 What is not judged, and limits

- Only nginx `combined` at `/var/log/nginx/access.log`, and only sshd lines the journal holds under the identifiers `sshd` and `sshd-session`.
- Behind a proxy no web rules but the decoy paths of section 19.8, and that alert has no source. No client address header is read.
- The "source" of a web line is what nginx wrote first. A custom log format that begins with a forwarded-for value, or `real_ip` that trusts
  every address, lets the client choose it: such a server's web alerts may name anyone.
- An `Accepted publickey` line whose certificate id holds ` from ` is not read, so that login is not seen.
- A restart empties the windows. Idle or on battery the passes are up to 20 minutes apart, and more than 512 KiB of web log or 256 KiB of
  login log between passes falls behind and in the end is skipped.
- A log that is rotated, or cut in place and grown past the old position, between two passes loses lines.
- Paths are not decoded (`%2e`). A folder listing that is answered 200 without a sort query is not told from a page. A login form that
  answers 200 to a wrong password does not count as a refused login. `srv-multi-stage` is raised only with probing among its stages.
- A server that is already taken over writes what it likes into its logs, or nothing. No finding is not proof of safety.
- Decoy paths (section 19.8) are found only as written. Missed: a request target in the absolute form (`http://host/path`), a request line
  with extra spaces or without its protocol, `/./` and `/../` forms, percent-encoding, upper case and a doubled slash. No false alert
  is worth more than a clever miss. Whoever reads `robots.txt` and stays away from what it lists is not seen, and whoever reads it can ask for
  a decoy from many addresses to make alerts. There is no decoy account, login name or API key: those need the application's own login log,
  which KAgent does not read.
- Somebody else can make visitors' browsers ask for a decoy (a link or an image on another page), so a source may be an honest visitor:
  read the alert before refusing an address. That `deny` takes an IPv6 network is from an example in the nginx page and was not tried.
- The nginx and `robots.txt` lines are from documentation, not tried on a server. That nginx logs a request answered by `return` like any
  other is inferred, not read.
- A decoy is on the owner's page and in what is copied from it, so a picture of the screen (screen watch, "look at my screen") or a tool
  that reads the clipboard can hold it.
- Not verified: any real server, real nginx or journal output, real ssh.

### 19.6 Tests

No network, no real ssh, no real log: every line is built by the test from fields. Each rule has a sample that must raise it and one that
must not; each threshold has the timelines one under, outside the window, split over two sources and one leg missing. A source scan holds
that the parser's result has no text field; a planted marker in every text position of the lines reaches no alert, stored state, audit
record, trace or API answer. The self test of section 10 (all checks) holds one built sample that must raise `srv-probe-burst` and one that
must not.

### 19.7 Signs on this PC (S6b; security work)

With the owner's switch on, KAgent looks every 5 minutes at the processes and loopback listeners of THIS PC and raises a KAgent alert for
three rules. It never stops a process, never changes anything and sends no request to any port. Three dangers decide the rules: a process
environment is full of secrets; process names, variable names and paths are written by whoever started the process (hostile data, never
instructions); and a wrong alert costs trust.

- **H1, opt-in.** `settings.seccheck.signs` gets `thisPc` (default false) and `trustedPrograms` (at most 50 names of 1 to 15 bytes of
  `[A-Za-z0-9._-]`; a bad one fails the save). Both are left out of the settings file while empty. Only the owner changes them, as the
  rest of `signs` (G1): no model tool sees or changes them, a paired phone needs a Step-up and a running turn's note shows no value. With
  `seccheck.enabled = false` (also: changed outside KAgent) or `thisPc = false` nothing under `/proc` is read by this feature.
- **H2, what is read**, all below one root folder (`/proc`; a test gives a fake tree): `comm` of every process (at most 4096 a pass, those of the
  daemon's own user first; the rest counted, said in the state and raised as a `host-signs-more` of its own, Info, with a second fixed
  sentence); `environ` only of processes whose owner is the daemon's own user id (the owner of the process folder), at
  most 128 KiB each, and a file that cannot be opened is skipped and counted, never an alert; the `exe` link only of a process that already
  carries the process name or variable marker of H5; `net/tcp` and `net/tcp6`, listeners on loopback addresses only. No program is started, no
  socket is opened, nothing is written outside KAgent's own store.
- **H3, environment values stay inside one function.** It takes the raw bytes and returns only: which proxy variable names are set
  (`HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` and their lowercase forms); for `SSL_CERT_FILE`, `NODE_EXTRA_CA_CERTS`, `REQUESTS_CA_BUNDLE`,
  `CURL_CA_BUNDLE` and `GIT_SSL_CAINFO` the name and the value when it is an absolute path; and the number of variable names that begin with a
  tool's prefix (H5). No other value, no proxy address, no other name. The bytes are dropped inside the function and no error carries any of
  them. A last entry cut by the 128 KiB cap is not read.
- **H4, `host-proxy-ca`.** A certificate variable points at an interception certificate when its path is absolute, is not under a system
  trust folder (`/etc/ssl`, `/etc/pki`, `/etc/ca-certificates`, `/usr/share/ca-certificates`, `/usr/lib/ssl`, `/usr/local/share/ca-certificates`,
  and any path with a component `certifi`; a path with `..` is under none), is a regular file (looked at with `O_PATH`, the last component not
  followed, and only then opened through that descriptor, so that no pipe or device is opened), is at most 256 KiB and holds 1 to 3 `-----BEGIN CERTIFICATE-----` blocks. No certificate is parsed. At most 64 distinct files are read in a pass; the rest is counted
  and said in the state. A proxy variable alone is nothing
  (a company proxy is not flagged); such a certificate without a proxy variable is Review; both in one process are High. A process whose
  `comm` is in `trustedPrograms` is not judged by this rule.
  There is one find per certificate file, whatever the programs that use it are called; its processes are counted once each, and it is High
  when any counted one has a proxy variable. A hash of the certificates of the file (the bytes between the `BEGIN` and `END` lines, nothing
  around them) is stored with the alert, so that another certificate at the same path is news.
- **H5, `host-attack-tool` and `tool-artex-marker`.** One table of tools in code, one entry: `artex`, process name `artex`, loopback listeners
  8787 and 8788 (both must listen), variable name prefix `ARTEX_`, and a folder `data` beside the program (the parent of `exe`) that holds the
  file `jwt.key` and the folders `traffic` and `transcripts` (only their presence is looked at; none is opened). These are four kinds of
  marker. Two or more different kinds in one pass: `host-attack-tool`, Review. Exactly one: `tool-artex-marker`, Info. Both say in fixed
  words that these are defaults anyone can change and that other programs use the same port: a lead, not proof.
- **H6, alerts.** Raised as a standing state (alerts.md section 1.2), cooldown 24 hours. Keys hold no process id:
  `signs:host-proxy-ca:this-pc:<first 12 hex of SHA-256 of the path>`, `signs:host-attack-tool:this-pc:<tool>`,
  `signs:tool-artex-marker:this-pc:<tool>`. Title and cause are fixed words. Evidence holds only: up to 3 program names (`comm`, cleaned, at most 15 characters) with the number
  of distinct names and of processes, a process id, variable names of the fixed lists, the certificate path (cleaned, at most 160 characters, quoted and called data), port
  numbers, the tool's name in the table and counts. In a program name and a path
  `'`, `"`, `[`, `]`, `<`, `>` and the backtick are shown as `_`; and the text of any alert cannot write the end marker of the fence a session
  gets it in. Nothing is proposed. Acknowledging through the agent always asks. A pass raises or opens again at most 3
  alerts (also an acknowledged one that would come back as new, as after a restart); an open one is only kept current. The highest severity
  goes first, within a severity the find that has waited longest (kept in memory), then one `host-signs-more`; what was only counted is told
  by a later pass. `host-signs-more` stores the largest rest since there was none, so a grown rest is told again. An open `host-proxy-ca` that rises to High gets the new cause and evidence.
- **H7, schedule.** A cadence of 300 s in the watcher's periodic checks: no new consumer. The first pass after the daemon starts waits one
  full cadence. With the watchers switched off (`watchers.enabled = false`) there is no pass. A pass runs on a thread of its own that neither
  the checks nor the shutdown wait for (a file of a mount that does not answer can hold it for ever), and no second pass starts while one is
  going on. One that is still going on after 60 s raises `host-signs-stuck` once (a standing state, fixed words, nothing proposed) and the page
  says that the last look did not finish, until it does.
- **H8, a server.** The check `server-listen` already reads the loopback listeners: when 8787 and 8788 both listen on loopback there is one
  finding (medium) with the same "a lead, not proof" sentence. The script and its version are unchanged.
- **H9, the rules.**

| id | What it says | severity | ATT&CK (our mapping) |
|---|---|---|---|
| `host-proxy-ca` | a program trusts a certificate that can intercept its encrypted traffic | Review, with a proxy variable High | T1557, T1553.004 |
| `host-attack-tool` | two or more kinds of the defaults of a known attack tool | Review | T1588.002 |
| `tool-artex-marker` | one kind of them | Info | T1588.002 |
| `host-signs-more` | further finds past the 3 alerts of one pass, counted | Review | - |
| `host-signs-stuck` | a pass has not finished after 60 s | Review | - |

The names: T1557 Adversary-in-the-Middle, T1553.004 Subvert Trust Controls: Install Root Certificate, T1588.002 Obtain Capabilities: Tool.

The page shows the switch, the trusted programs and the last pass (fixed words and counts, kept in memory only).

**Limits.** All names and defaults can be changed, so no alert is no proof of safety. A trusted program is matched by its name, which any
process can choose. A certificate file behind a link as the last component, under a folder named `certifi`, or with 4 or more certificates
avoids `host-proxy-ca`. Only the variables set when a program started are seen. The model's file and shell tools can read `settings.json`, and
so which programs are trusted (19.1 G1). A stream of new finds of a higher severity is told before a waiting one of a lower severity. Only processes of the daemon's own user show their
variables. A path is looked at on this PC: a process in a container may mean another file. A certificate inside a large bundle, or installed
in the system store, is not seen. A program that lives shorter than the 5 minutes between passes is not seen. After a restart of the daemon,
an acknowledged find that is still there is raised once more. Not verified: any real attack tool.

### 19.8 Decoy paths (S9; security work)

For a server whose attack signs are switched on, the owner can let KAgent make 4 decoy paths: addresses that nothing links to and no honest
visitor asks for. A request for one in the server's access log is a High alert at once. KAgent changes nothing on the server and blocks
nobody: the owner gets the lines to put there himself. The decoy list is the owner's secret: whoever knows it can avoid it or make false
alerts.

- **Y1, who and where.** Decoys belong to a target of kind `server` whose signs are switched on. They are made, replaced and removed only by
  the owner's click (the two routes of section 11; the page gets the list with the target in `GET /seccheck`). A paired phone needs a Step-up to
  make, remove and read them, and its `GET /seccheck` never holds them (section 22.2); an agent token gets 403, and no tool has an action for them.
- **Y2, making.** 4 paths, no two equal, each `/` + one of the 8 words of a list in code (`backup`, `old`, `export`, `private`, `staging`,
  `internal`, `archive`, `dump`) + `-` + 12 random characters of `[a-z0-9]` + one of `/`, `.zip`, `.sql`, `.bak`. Only `[a-z0-9./-]`, at most
  48 bytes. Nothing anybody types goes into a path.
- **Y3, storing.** A table of their own in `seccheck.sqlite` (0600). Removed with the target, and when the server's signs are switched off
  (the owner's own change: a section changed outside KAgent removes nothing). With `seccheck.enabled = false` they are kept. They are not in
  `settings.json`, the signs record, an export, a ticket, a report, an alert, an audit record, a log line or a model request. The page's
  snapshot that the `ui` tool can ask for leaves the decoy block out.
- **Y4, matching.** While a web line is parsed: the request target before `?`, compared byte for byte (no decoding, no change of case) with
  the server's decoy paths; a decoy that ends in `/` also matches without that last `/`, and matches every path that begins with it (the
  folder's name holds 12 random characters, so whatever is asked for below it was asked for by somebody who read it). A match is the path class `decoy`; the text is dropped
  as every path is. A request line that is not `METHOD target HTTP/x` matches nothing. Status and method do not matter.
- **Y5, the rule `srv-decoy-touch`, High, ATT&CK T1595** (our mapping). One sign per source with one or more such requests in the window, a
  new one among them; the count is the number of requests. No threshold.
  - A trusted source is not judged, so the owner can try his decoys from a trusted address without an alert.
  - Behind a proxy the other web rules are off, but decoy requests are kept without their source: one alert that says the server is behind a
    proxy and the source is not known, and shows no address. The trusted list cannot apply there (the log holds the proxy's address).
  - Decoy signs come before every other sign of a pass and are apart from the cap of 5 (G7a): the other rules keep their 5 places beside
    them. Per server at most 20 addresses in one hour (3600 s) are told one by one; the further ones of a pass are counted in one alert of this
    rule (every visitor can read `robots.txt`, and an alert per address without an end would push out every other alert). That counted
    alert keeps the number it was first raised with while it is open, and counts the later passes. The budget is held in memory: a restart,
    or switching the watching off and on, starts it again.
  - Once read, decoy requests are also held apart from the caps of G8, so a flood of other requests cannot push one out of the window. A
    log that grows faster than it is read, or is rotated between two looks, can still lose one before it is read: with decoys the state of
    such a pass (a jump after 3 full reads, or a rotated log) says "a request for a decoy path may be in what was not read".
  - Cooldown 1 hour per source, as for every rule.
  - Title and cause are fixed words; the cause says "most likely" someone is looking. Evidence: the time span, the count, the source when
    known, and for a known address one fixed line to refuse it in nginx, `deny <address>;` (an IPv6 source is called "this network" and the
    line holds its /64), made from the parsed address, never from log text, followed by the fixed sentence "Not if this is your own address,
    a proxy or a shared network: a link on another page can make anyone's browser ask for the path." For an inside address (loopback,
    private, link-local, carrier-grade NAT, unique-local) there is no line. Nothing is proposed and KAgent offers no action; acknowledging
    through the agent asks every time.
- **Y6, what the page gives the owner**, all of it fixed text and the generated paths:
  - `robots.txt` lines: `User-agent: *` and `Disallow: <path>` for each decoy. The file is public: a crawler that keeps its rules never asks
    for these, and someone who reads it to find hidden things does.
  - optional nginx lines for each path: `location = <path> { default_type text/plain; return 403 "Automated testing of this site is not
    authorised. Stop.\n"; }` (one line in the page). The notice is free, harmless and never counted as a protection.
  - how to try it: the first look after switching on reads nothing, so wait until the logs were read once; then ask for one decoy path from
    an address that is not trusted; the alert comes at the next look (5 to 20 minutes).
  - one line when nothing is being read (the feature off, or the server's proof has lapsed).
  - for a server behind a proxy: one open alert covers every later touch until it is acknowledged (there is one key without a source).
- **Y7, off means off.** Without decoys the pass judges as before. With the feature off decoys are kept and nothing is read.

## 20. Tickets, retests, export and the hardening guide (S8; security work)

A finding's text comes from checks of hostile things (a repository, a site, a server). It was cleaned when it was stored, but every new place it
travels (a ticket a model reads, a file the owner opens in a spreadsheet, an archive handed to somebody) is a new sink.

### 20.1 Rules

| Rule | What it says |
|---|---|
| E1 | Only the owner's click. Ticket, retest and export are routes of the owner's page. The tool `security_check` gets no new action; an agent token is refused as for every other route of the feature, a paired phone needs a Step-up (section 22) |
| E2 | A ticket is built from a fixed template and the finding's stored fields; the evidence text is not copied into it. One open ticket per finding |
| E3 | A retest never overwrites: it is a record of its own, and a retest that could not look never fixes a finding |
| E4 | An export holds what the report already shows: the same cleaned fields and the same masking. Nothing is read again from the target |
| E5 | No text of a finding can run in a spreadsheet, or make a link, an image, HTML or a heading in Markdown |
| E6 | An archive is checked against its manifest before it is handed over; over a cap the export is refused, never cut |
| E7 | A download goes to the owner's browser, or to the owner's paired phone after a Step-up (S10; before: the browser only), with fixed headers, and leaves one audit line without finding text |

The switch `enabled` gates a retest as it gates a run. Tickets and exports read what is stored and work with the switch off.

### 20.2 A ticket from a finding (E2)

`POST /seccheck/findings/:id/ticket {project}`: `project` is the folder of a project, or `inbox`. It is picked by the owner in a select and never
guessed; without it the answer is 400 `bad_project`. The answer is `{ticket, created}`.

- Title: the finding's title. Labels: `seccheck`. `doneWhen`: "this check no longer finds it". No kind, so creating it starts nothing.
- `outsideText: true` (tickets.md section 13): the text came from a checked thing, so a brief fences it and no move starts it.
- Description, fixed lines; every value is one cleaned line inside a Markdown code span:

```
Security check finding (source: seccheck).

- Target: `<label>`
- Check: `<check title>` (`<check id>`)
- Severity: `<severity>`
- Where: `<where>`
- Fix: `<fix>`

Done when: this check no longer finds it.

Finding: `<finding id>`
```

- The evidence text is not in the ticket. A model that works on the ticket reads evidence only through the report of `security_check`, under its
  fence and its cloud rule (section 10).
- One open ticket per finding: while the stored ticket is not `done` or `dropped`, a second click answers it with `created: false`. In every
  other case (none stored, closed, deleted, or moved out of the Inbox, which closes it and copies it under a new key) an open ticket labelled
  `seccheck` with the finding's id line is looked for first; its key is stored and answered. Only without one is a new ticket made.
- The finding keeps the ticket's key and nothing else of the ticket. A retest never changes a ticket.
- One audit record `{phase: "ticket", finding, target}` is written before the ticket is made; when it cannot be written, nothing is made.
- A click that returns an existing ticket writes none.

### 20.3 A retest (E3)

`POST /seccheck/findings/:id/retest` answers 202 `{runId}`. It starts only the finding's check on the finding's target through the run path of
section 7, so proof, the one run per target, the limits, the audit record and Stop hold unchanged. A refused start (switch off, not proven,
lapsed, busy, target not on the list) leaves no record. A finding that was removed with its target is 404 `not_found`.
On the page a retest is an action of its target: while the request is pending (a server is proved again first) the target's buttons are held
and the page looks again every second, so the run and its Stop show.

The record is written before the run shows as ended: `{id, finding, at, toolVersion, checkVersion, run, result, reason}`.

| result | when | the finding |
|---|---|---|
| `gone` | the check ran to the end, looked at the place and did not find it | `fixed` (an `accepted` one too) |
| `still_there` | the check ran to the end and found it | `open`, or stays `accepted` |
| `not_checked` | the check was skipped, failed or stopped, or did not read the place | not changed by the retest; `reason` says why |

"Did not read the place" is the rule of section 8 that keeps a finding from being fixed: a tracked file that is binary or too large now,
missing from the working tree or replaced by a link or another thing that is no regular file, a part of a server that did not answer or a
folder its login cannot search, a place a site check could not judge, such as on a site that answers every path alike. A failed run that nevertheless saw the finding is `not_checked` too; the run
itself treats what it saw as every run does.

Records are listed under the finding, newest first, at most 50 per finding: the oldest go, with their snapshot, and `retestsTotal` says how many
there have been. A snapshot stays as long as its record, also of a finding fixed for more than 90 days. Each retest adds one evidence snapshot of role `verification` (the retest, its result and, when found, the evidence of the
check). A retest closes the finding, never the ticket. A daemon that stops during a retest leaves no record; the run is `failed` (section 7).

### 20.4 Export (E4 to E7)

`GET /seccheck/findings/:id/export?format=` and `GET /seccheck/targets/:id/export?format=` with `md`, `json`, `csv` or `zip`. The first holds one
finding, the second the report of a target: its last run, all of its findings (also `fixed` ones, with their state), the in-scope assets, how
many other addresses were seen, "Not checked" for that target, and "No findings is not proof of safety."

The content is the stored, cleaned fields, the retests and the evidence text as stored (redacted and capped as stored). Nothing is read from the
target. The setting `cloudReports` has no say: nothing leaves the machine but the download.

**JSON** (`formatVersion` 1; times are seconds since 1970 UTC):

```json
{"formatVersion": 1, "toolVersion": "0.0.3", "madeAt": 1800000000,
 "target": {"id": "t_8f3a1c90", "kind": "repo", "value": "/home/me/shop", "label": "Shop"},
 "run": {"id": "r_...", "at": 1800000000, "state": "done", "checks": [{"check": "files", "version": 1, "outcome": "ran", "why": null, "note": "..."}]},
 "findings": [{"id": "f_...", "check": "files", "severity": "medium", "title": "...", "where": ".env", "caveat": "...", "fix": "...",
   "state": "open", "acceptedReason": null, "acceptedUntil": null, "firstSeen": 1800000000, "lastSeen": 1800000000, "ticket": null,
   "evidence": [{"sha256": "...", "role": "proof", "size": 4, "text": ".env"}],
   "retests": [{"id": "v_...", "at": 1800000000, "toolVersion": "0.0.3", "checkVersion": 1, "run": "r_...", "result": "still_there", "reason": "..."}],
   "retestsTotal": 1}],
 "assets": [{"kind": "repo", "value": "/home/me/shop"}], "otherAssets": 0,
 "notChecked": ["..."], "notice": "No findings is not proof of safety."}
```

`run` is null for the export of one finding and for a target that never ran; a check of a run leaves out `why` and `note` when there is none, as the
run route does. Why the proof of a site or server failed reads here as in the report of section 10 ("the proof was not found; why is on
the page"): an address it resolved to or a host it redirected to is in no format.

**Markdown** (E5): our own headings and words. Every value that is not ours is one cleaned line in a code span (backticks in it become `'`), so it
makes no link, image, HTML, table or heading. Evidence text is an indented code block, every line of it indented.

**CSV** (E5): one row per finding; `id,target,check,severity,title,where,caveat,fix,state,acceptedReason,acceptedUntil,firstSeen,lastSeen,ticket,retests,lastRetest,modelClaim`
and a last column whose header is the sentence that no findings is not proof of safety. Every cell is quoted, quotes are doubled, line breaks
stay inside the quotes, rows end with CR LF. A cell that starts with a tab, a CR or a LF, or whose first character after spaces and quote
marks is `=`, `+`, `-`, `@` or one of their full-width forms `＝ ＋ － ＠`, gets a leading `'`. A spreadsheet set to another separator (`;`,
tab) does not see our quotes in the middle of a row and starts cells inside our values, so the same `'` is put after every `;`, tab, CR or LF
inside a cell that such a character follows. No evidence text.

**Zip** (E6): written by a small writer of our own (stored entries, CRC-32 of `flate2`): `report.md`, `findings.json`, `findings.csv`, one file
per evidence snapshot named by its sha256, and `manifest.json`:

```json
{"formatVersion": 1, "toolVersion": "0.0.3", "madeAt": 1800000000,
 "entries": [{"name": "report.md", "bytes": 812, "sha256": "...", "role": "report"}]}
```

Entry names are those four or 64 hex characters, never text of a finding. Before the bytes are handed over the archive is read back from memory:
every header, CRC, size and sha256 must match the manifest, and the set of names must be the manifest's. Only the layout that was written is
accepted: the entries follow one another from the first byte, then the directory, which ends where the end record starts; both entry counts
are equal; the two headers of an entry hold the same version, flags (0), method (0), time, date, CRC, sizes and name; a name of 64 hex
characters is the sha256 of its entry. A mismatch is an error and nothing is sent. A stored evidence piece that does not match its hash is 500 `evidence_mismatch` for every format that holds evidence (`md`, `json`, `zip`);
it is never an empty file.

Caps: 2 000 findings and 20 MiB for an export (the archive, or the file). Over a cap the export is 409 `too_large` with a sentence. The
files of an archive are added up as they are made, and over the cap nothing further is built. One export is made at a time: a second one
meanwhile is 409 `busy` ("another export is being made: try again when it has finished"), and on the page the four buttons are disabled
while their download runs.

**The download** (E7): `Content-Disposition: attachment; filename="kagent-security-<target id>-<date>.<ext>"`, `X-Content-Type-Options: nosniff`,
`Cache-Control: no-store`, and `text/markdown; charset=utf-8`, `application/json`, `text/csv; charset=utf-8` or `application/zip`. One audit
record `{phase: "export", target, finding?, format, findings}` per export; when it cannot be written, nothing is sent.

### 20.5 The hardening guide

A table in code (`seccheck/guide.rs`): `{id, point, why, coveredBy: a check id or "by hand", howToCheckByHand}`, shown by
`GET /seccheck/guide` in the page "Hardening guide" and listed in `docs/GUIDE.md`. The words are our own. Every `coveredBy` names a check of the
table of section 6 or is "by hand", and every check of that table is named by at least one point (tested both ways).

A point that a check covers shows that check's last result for each target it applies to: "last run found nothing" or "last run found N"
with the date, "last run was skipped" or "failed", "not run". Never "safe". For `proof` it is "proven" or "not proven", for `inventory` "last run
listed the files". A run that did not look at everything (a file, a part of a server or a path it could not read or judge, a binary change
or a cut line of the history) adds ", some of it was not read", stored with the run; "found N" counts only the findings that run saw, not
older ones that stay because their place was not read.

### 20.6 Limits and not verified

- Only the owner can still try: the downloads in their own browser, the CSV in their spreadsheet program, the zip handed to somebody.
- The guard of CSV cells covers the characters named above; a spreadsheet program with other formula starts is not covered.
- A CSV opened with `;` or tab as the separator shows our columns wrongly split; only no part of it reads as a formula. Choose the comma.
- The manifest shows that an archive is complete and consistent, not who made it: it is not signed.
- A retest looks with the check's own rules: `gone` means this check no longer finds it, not that the weakness is gone.
- A ticket's text is a copy: a finding that changes later does not change its ticket.

## 21. The deep audit of a repository (S2b; security work)

A model reads one registered repository, read-only, and says where it looks weak. A second reading tries to disprove each point, and only what
survives is stored, as "found by review, not tested". It starts by the owner's click and in no other way: no schedule, no tool, no
agent. On a paired phone that click needs a Step-up, and so does the switch `cloudCode` (section 22). Nothing is written to the repository and nothing of it is run.

### 21.1 Rules

| Rule | What it says |
|---|---|
| A1 | The model has exactly three tools, `audit_list`, `audit_read` and `audit_search`. They read tracked files of this repository only, through `Beneath` (section 16.1). Any other name in an answer is refused at execution and counted; no other tool is ever shown |
| A2 | No secret reaches a model. Before any text leaves the reader, each line that holds a secret is replaced by a fixed marker; files of key material cannot be read at all (21.3) |
| A3 | A local model only, unless the owner switched `cloudCode` on for this very repository. Without it and with no local model the audit is refused; it never falls back to a cloud model. One function decides, before the run and before every request |
| A4 | Text of the repository, and text a model wrote, goes into a prompt only between a fence line and an end marker that the text cannot forge (`kagent-core/src/fence.rs`), with the control words of chat formats defused (`<|`, `<start_of_turn>`, `[INST]`, `</s>` and their like). It changes no tool, no target, no budget and no stored text but the claim of 21.5 |
| A5 | At most **200 model requests** and **30 minutes** a run, constants in code. The spend caps and the ask line hold too, as for unattended work (`spend.md` section 4): there is no card, the run ends |
| A6 | More than **2,000 tracked text files**: refused before any request. No sampling |
| A7 | Five areas, one worker each; then one worker per candidate that tries to disprove it. Only an answer `keep` with a reason stores it. A candidate whose file or lines do not exist is dropped by code |
| A8 | Titles, severities and fixes come from a fixed list; the one text a model wrote is the claim, cleaned, cut and shown as a model's words. A finding that a later audit does not see stays as it is |
| A9 | The audit record is on the disk before anything is read. No text of the repository, no path and no word of a model or of a provider's error is written to the daemon's log by this module |
| A10 | The owner's page shows the switch, the model that would be used, Start, Stop, how far it is and what it used |

### 21.2 Which model

The first of these that may read the code: `chatModel`, `fastModel`, `fallbackModel`, then the first enabled chat model on a local provider. A
model may read it when `cloudCode` of the target is true, or when it is **local**: `is_local` of its provider (`chooser.md` section 2), for a
route every entry of it, and not a model that an Ollama only passes on to its cloud (a name ending in `-cloud` or `:cloud`). A model on the
owner's own network counts as local, as everywhere in KAgent; the tool `security_check` uses the same rule for who may read a report (section 10). A
request to a local provider follows no redirect: a server that answers with one ends the request, so it cannot pass the code on. A project rule
that forbids the provider for this folder holds as well (`routes.md` section 12).

Of a route the first usable entry is taken and kept for the whole run: an audit does not move on to another model. The decision is made again
before every request, so switching `cloudCode` off, or a provider that is no longer local, ends the run at the next request.

`no_model` is the refusal: "No model on this computer can read this code. Add a local model, or allow a cloud model for this repository."

`cloudCode` is set by its route only (section 11), with an audit record first. It goes with its target. The switch allows a cloud model, it does not name one: the
model follows the model settings. So the page always shows the model and provider the next run would use, its question before switching on names the one it would
be then, and the audit record and the note of a run name the one it used.

### 21.3 What the model can read

The tracked names are listed by git in the sandbox and read as in section 16.1; without a sandbox the audit is `skipped`. Every file is read once
before the first request, to count the text files and to collect the secret values. From the list are left out, and each kind is counted in the note:

- key material: the names of section 16.4, every `.env*`, `.key`, `.p8`, `.pfx`, `.keystore`, `.kdbx`, `.ppk`, `id_ecdsa`, `id_dsa`, `.npmrc`,
  `.pypirc`, `.netrc`, `.pgpass`, `.htpasswd`, `.git-credentials`, `.my.cnf`, `kubeconfig`, `.kube/config` and `credentials` files;
- a name that is not UTF-8, holds a hidden character, a marker or a secret, or one that cleaning would change;
- binary files, files over 1 MiB, links and what is gone.

Hidden characters are taken out of a text first, so none can split a secret. Then a line is replaced by
`[KAgent left this line out: it looks like a secret]` when one of these holds (`deep_secrets.rs`; stricter than section 16.2, which stays as it is:
here a false hit costs one line):

- a pattern of section 16.2 touches it (every line of a key block);
- a name like a password, a token or a key is given a value in quotes of 4 or more characters, whatever they are, after `=`, `:`, `=>`, `:=`, a
  comparison, a comma (`define('DB_PASSWORD', '...')`) or `value=`; or stands as a tag around it (`<password>...</password>`);
- the same without quotes in every file that is not source code by its ending (Dockerfile, `.cnf`, `.tfvars`, `.service`, `.md`, no ending), also as
  `ENV NAME value` and `--password value`. The bare name of a variable (`${DB_PASSWORD}`) is no value;
- a name ending in `key-data` or `.key` is given a value: any outside source code, one of 32 or more characters in source code;
- it holds the password of an address (`https://user:password@host`), in a lockfile too;
- it holds the header of a private key, as it is or in base64, or key material within 200 lines after one;
- it holds a value found anywhere in the repository, those of key material files too: one of section 16.2, or one of 8 or more characters (16 when it reads like
  an example) that one of the forms above gave to a telling name. Not looked for in other lines, though its own line is left out: the value of a
  name such as `token_type` or `password_file`, a lower-case word that itself names a secret (`access_token`), a lower-case path or media type, an address,
  and a plain word after a colon in a text file (`Password: required`).

The line numbers stay. A search looks in the text after this, so it cannot be used to guess a value. The note says how many lines were left out as secrets
in how many files, and beside it the files of key material, the binary files and the others that were not read.

| Tool | Input | Answer |
|---|---|---|
| `audit_list` | `folder?`, `from?` | readable paths under a folder, in pages |
| `audit_read` | `path`, `from?`, `to?` | numbered lines, at most 300 |
| `audit_search` | `text` (2 to 100 characters, no pattern), `folder?` | at most 40 lines with their place |

An answer holds at most 12 KiB, a line at most 400 characters; a search reads at most 64 MiB. An answer of a model may hold 6 calls; more are not done.

### 21.4 The run

One run per target, in the run slot of every check (section 7); the 120 s of a check do not hold here. The steps:

1. The plan is made by code: the area, the fixed list of classes, the open findings of the code check on this repository (title and place), and
   the places the earlier areas of this run already confirmed (class and place, no word of a model).
2. **Areas**, one after another, each in a conversation of its own with at most 20 requests: the exposed surface; side doors of the login (recovery,
   invitations, partner access); who owns a record; passwords; sessions and secrets. The answer is JSON with at most 5 candidates
   `{file, from, to, class, claim}`. More are counted and not looked at.
3. By code: the file is one of the readable ones, the lines exist, there are at most 60, the class is of the list, and
   a letter or digit stands in them. Else the candidate is dropped. One with the class and the lines of a finding of this run (a second place with
   the same lines) is not looked at again; the note counts it as "with the same lines as another finding".
4. **Disprove**, right after its area: a fresh conversation per candidate with at most 4 requests, which gets the lines, the candidate and the tools, and is told
   to find why it is wrong. Only `{"verdict": "keep", "reason": "..."}` with a reason keeps it. Anything else drops it.

5 areas x (20 + 5 x 4) is 200, so while no request fails an area cannot use up what a later one needs. A request that fails is made once more, and
both count: a run with failures can reach the 200 before its last area, and then ends early. A second failure in a row ends the whole run, not
only its area. The provider layer's own retries of a busy server are not counted.

A run that ends early (requests, time, spending, the model, the switch) stores what survived so far, and its note starts with `partial:` and why. An
area whose answer is never the JSON that was asked for is not finished: the run goes on with the next one, and its note starts with `partial:` and the
number of such areas. The outcome is `failed` when no area was finished, also if a finding of the first one survived and is stored. Stop stores nothing, as for
every run. A repository over the limit of A6 ends as `refused`. Nothing of a conversation is kept. "Not checked" names the last deep audit when it failed,
was skipped or ended early.

### 21.5 Findings

- Check `deep-audit`; asset `file`; place `path:from-to`; the id hashes the path, the class and the lines, so lines that only moved are the same finding.
- `claim`: control and hidden characters, markup characters and links taken out, secrets redacted, at most 400 characters. It is a field of its own,
  shown as "Written by a model, not checked". It is in the finding on the page and in an export. The tool `security_check` and a ticket never hold it:
  another model reads those.
- Evidence, role `proof`: the place, the class and a keyed hash of the lines (HMAC with the key of section 16.2), never the lines.
- Caveat: "Found by review, not tested."
- **Closing.** A review sees something else each time, so absence says nothing. The owner accepts a finding (section 8), or a **retest** closes it: it
  asks no model and reads the file again. The same lines anywhere in the file: `still_there`. The lines gone or changed, or the file no longer
  tracked: `gone`, and the finding is `fixed`, which says that this code is no longer there, not that the weakness is. A file that cannot be read: `not_checked`.

### 21.6 Tests

A scripted model and temporary repositories: no real model, no network. One test for each rule: another tool name, `..`, an absolute path, a link and an untracked
file; a planted key that is in no request, finding, export, record or answer, also when it is split by a hidden character; the four cases of the model choice;
a hostile file with orders, a forged end marker and a tool call written as text; the limits of requests, time and spending, each also against a caller that allows more;
the caps of one answer; every form of 21.3 in a row of its own; the control words; a local server that answers with a redirect; 2,001 files; a candidate
that does not exist; keep, drop and nonsense from the second reader; a second audit that sees nothing; the retest.

### 21.7 Limits

- A reviewer that finds nothing has proven nothing, and a finding can be wrong: both readers may be the same model, and a hostile repository can talk to both.
  What it can win is a false or a missing finding, never a read outside, a request elsewhere or a stored text beyond the claim.
- A secret of no known shape and with no telling name is not recognised and is read like other code. So is one that stands on another line than its name
  (a YAML block, `name:` over `value:`), one shorter than 4 characters, and one without quotes in source code.
- 20 requests an area is a sample of a large repository: the note says how many files there are, not that each was read.
- A provider's own error text can hold a part of a request, and the provider layer may log it when it asks a busy server again.
- An Ollama can pass a model on to its cloud under a name that does not say so (an alias made with `ollama cp`, or a model made from one). Only its own
  file (`remote_host`) tells, which KAgent does not read here, so such a model counts as local. What a local server does with a text it was sent is not seen either.
- A model without a price is not held by the spend caps (`spend.md` section 3.4); the 200 requests still hold.
- Not done by the audit: the git history, packages, running anything.

## 22. From a paired phone (S10; security work)

**What changed, and when.** From S1 to S2b a paired phone was refused every route of this feature and its settings, with a Step-up too. On
2026-12-31 the owner decided that everything the page does is available on the phone, with a Step-up (`remote.md` section 9) for every action and
every secret. Nobody else gained anything: outside agents, MCP, subagents, workers, live voice, Telegram and the tool `security_check` in a turn
of a phone are refused as before, and the card of the tool's `run` still takes no yes from a phone.

Four dangers decide the rules: a stolen unlocked phone; the Gateway is a path from outside; a server check uses the owner's ssh; and a switch
turned from afar changes what may leave the machine.

### 22.1 Classes

The classes are those of `remote.md` section 6.4, looked up from the matched route. A route in no table stays refused.

| Class | Routes under `/seccheck` |
|---|---|
| Pass | GET `/seccheck` (without the secrets, 22.2); GET `/runs/:id`; GET `/findings` (without the words, 22.2); GET `/guide`; POST `/runs/:id/stop` |
| Step-up | POST `/settings/confirm`; POST `/selftest`; POST `/targets`; DELETE `/targets/:id`; POST `/targets/:id/verify`, `/run`, `/audit`, `/cloud-code`; POST and DELETE `/targets/:id/decoys`; GET `/targets/:id/secrets`; GET `/targets/:id/export`; POST `/findings/:id/state`, `/retest`, `/ticket`; GET `/findings/:id/words`; GET `/findings/:id/evidence/:sha`; GET `/findings/:id/export` |
| Step-up | `PUT /api/settings` with the key `seccheck`, whatever is in it. The targets are still refused there (section 4) |

Stop passes because it only ends something. The rows are pinned (`remote/routes_pinned.txt`), so one that goes back to "passes" fails a test.

### 22.2 The remote view

- **P1.** A secret here is a proof token (who has it can put it where it proves a name), a decoy path, the text of an evidence piece, an export, and the
  words of a finding: `claim`, which a model wrote after reading the owner's code, and `acceptedReason`, the owner's own text. No answer of a passing route holds one for a phone.
- **P2.** For a phone a target in an answer leaves out `token` and `decoys` and names what was left out: `withheld: ["decoys", "token"]`, absent when there is
  nothing. It holds for `GET /seccheck` and for the answers of `verify` and `cloud-code`: a Step-up for a switch is no wish to see a secret.
  A finding leaves out its words in the same way: `withheld: ["acceptedReason", "claim"]`, in `GET /findings` and in the answer of `POST /findings/:id/state`.
- **P3.** The secrets come from `GET /targets/:id/secrets`, the words of one finding from `GET /findings/:id/words`, and in the answer of the request that made them (`POST /targets`, `POST /targets/:id/decoys`). The
  handler looks at the Step-up itself as well as the door: without one the answer has only `withheld`.
- **P4.** What a phone reads without a Step-up is still the owner's, and it is exactly this: the switches; of a target its id, kind, value (folder, host name or ssh alias),
  label, when it was added, its proof state with the reason a proof failed, its last run, and for a repository the state of the deep audit with the name of its model, for a server
  the counts and fixed sentences of the last look at its logs; of a run its checks with outcome, reason and note; of a finding its id, check, severity, title, place,
  asset, caveat, fix, state and dates, the hash, role and size of each evidence piece, the ticket's key and the retests; the assets (hosts, addresses, files); what was not
  checked; the guide with its results; the trusted addresses and programs, and the counts for this PC. The owner decided so; an unlocked phone in other hands
  shows where his things are weak.
- A phone reads the `revision` with the list (section 4) and sends it back in the body it signs. It tells the phone nothing that P4 does not.
- Every answer that can hold a target, a finding or a secret, and the downloads, are `Cache-Control: no-store`, for the window too. In a settings answer or event a phone still reads `{enabled}` only.

### 22.3 What is recorded, and whose work it is

- **P5.** An audit record of kind `seccheck` is on the disk before the work, with `remote: {device, name, remoteSession}` and `who: "phone:<device id>"` in place of
  `owner`: for a run, a retest, a deep audit, Verify, the cloud switch, a ticket, an export and the self test as before, and from S10 on also for a target added
  or removed, decoys made or removed, a finding accepted or opened again, the settings confirmed, and the switches. The record of the end of a run names the device too.
- The record of the switches is `{phase: "settings", changed: {<key>: true | false | "changed"}}` with keys of a fixed list. That of a confirm is `{phase: "settings-confirm", inForce:
  {enabled, cloudReports, thisPc, watchedServers}}`, with the values that hold from then on. An address, a program name, a
  decoy path, a token, a reason and the value or label of a target are in no record.
- **P6.** For a phone, reading the secrets of a target, the words of a finding or an evidence piece is recorded too (`phase: "read"`), because a read has no other line.
- When the record cannot be written, the request of a phone is refused with `audit_failed`. For the window the new records are a note: it is not kept from
  switching something off by a full disk.
- **P7.** A run belongs to the device that started it (`remote.md` section 10.2): when the device is revoked or the Gateway key ends, the run ends as stopped, with
  "the phone that started this was revoked", and is counted in `stoppedRuns`. A run whose check has not begun (the proof is still
  being read again) ends with the request that asked for it: it has the same end in the list and its `end` record, and is not counted. Mode `off` stops nothing.
- **P8.** The self test runs once at a time and for at most 120 s, and needs the switch `enabled`, as the tool does.
- **P9.** `PUT /api/settings` is finished or not begun: its record, the save, the seal and the end of what was switched off are one piece of work, which goes on when the connection or
  the pairing of the phone ends in between. A phone that is out before the save changes nothing, and the record then has `refused: "stopped"`.

### 22.4 Tests

Every route of the router has a class, read from its source; each Step-up route is refused through the real door without one and runs once with one; planted tokens
and decoy paths are in no passing answer and in the signed ones; an agent token is refused on every route, and KAgent's MCP server reaches none of the new ones; the settings key needs a Step-up from a phone and is
refused to the tool; every record names the device and holds no secret; a revoke ends the run; the real daemon behind the real Gateway, with a signing phone.
The revision (section 4): for each list and for the confirm, from the window and from a phone, a change between the look and the write is kept and the write refused; also a change after the
record and before the save; a signed body with another revision is refused by the door.

### 22.5 Limits

- No real phone and no real Gateway outside the tests was used. What the app keeps on the phone is the app's (`remote-app.md`).
- A Step-up shows the owner what the app says he signs: for a request the daemon gives no text of its own (`remote.md` section 9.3).
- A server check from a phone can wait for the proof of the server before it answers (section 18.2). The app must bear a slow answer; when the connection is lost
  before the check has begun, the run is stopped.
- A phone app from before the revision can still overwrite a change it did not see (section 4, R5).
- What a phone added, accepted or switched stays after a revoke, as everything a phone leaves behind (`remote.md` section 10.2); the records name it.
