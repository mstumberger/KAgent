# Event triggers (v0.0.3, security work)

A trigger starts a workflow from an event: another run ended, or a pull request changed on GitHub (polled with the owner's own `gh`, no
webhooks). The owner writes it, approves the exact workflow by its hash and switches it on. Before a run starts a receipt is written, so
the same event never starts two runs.

Code: `crates/kagentd/src/triggers/`; the event record is `crates/kagent-core/src/workflow/event.rs`. Tested on fakes only: section 9 says
what only a real `gh` can show.

## 1. Threats, in plain words

- **The text of an event is a stranger's.** Anyone who can open a pull request writes its title, its branch name and its labels; a run's title
  can come from a model. It is data: it is validated, it reaches a worker only inside a fence that says so, and it never chooses the
  trigger, the workflow, the project, the goal, a model or a tool.
- **A model must not make work start by itself.** No tool, agent route, MCP tool, hook or bot command makes, changes, enables or fires a
  trigger. The files are on the protect list (a card in every mode, `hooks/protect.rs`).
- **The same event again.** A poll after a crash, two events at once or a restart must not start a second run (section 4).
- **A workflow that changed since the owner approved it** starts nothing (section 2).
- **A worker can still be fooled by what it reads.** The fence tells it; what it may do is limited by its profile, the permission engine,
  the checks' approval and the push card as in any run. A trigger gives a worker no right it did not have.

## 2. The trigger (`<config>/triggers.json`)

```json
{"id": "trg_1a2b3c4d", "name": "pr-ready", "enabled": false, "workflow": "implement-review", "definitionHash": "<sha256>",
 "approved": {"workflow/implement-review": "<sha256>", "subagent/implementer": "<sha256>", "subagent/reviewer": "<sha256>"},
 "project": "/home/me/src/app", "goal": "Look at this pull request. Never merge.",
 "source": {"type": "github", "repositories": ["me/app"], "events": ["pr_updated", "checks_failed"], "labels": [], "branches": ["kagent/*"],
            "ignoreBots": true, "ignoreDrafts": true, "pollMinutes": 10},
 "policy": {"overlap": "skip", "cooldownSec": 600, "cooldownFrom": "finish", "failedCounts": true, "maxPerDay": 20}}
```
or `"source": {"type": "run", "workflows": ["plan-implement-review"], "outcomes": ["done"], "project": null}`.

1. The file is `{"triggers": [...]}`, written only by the owner's routes (mode 0600, atomic). An unknown field fails. A file that cannot be read
   means no trigger fires and no route writes it; the page says so. At most 50 triggers; a name is unique and follows the rule of workflow names.
2. A new trigger is off, whatever the request says. The owner switches it on.
3. It names ONE workflow and holds the **approval hash** of what the owner saw: the request carries `definitionHash`, and one that is not the
   approval hash now is refused (409). Switching on or off, or changing another field, never renews the approval.
4. **The approval covers the workflow and the profiles of its workers** (`workflow/approval.rs`). Its parts are the hash of the definition and
   of every profile a worker of it can have: the steps', the hard one's, the team's and the ones a team's members review with. A profile is
   hashed whole, in the serialised form the pins of a run use (`workflows.md` section 28): prompt, model, tool groups, read-only, iterations,
   output contract; of a coding agent its tool, mode and model. The approval hash is the SHA-256 of the parts. `approved` keeps the parts,
   written by the daemon and only used to say what changed: the hash alone decides.
   - When an event comes and the hash differs, nothing starts until the owner approves again (opens the trigger and saves it). The decision is
     `definition_changed` and names what changed: the workflow, or the profile by its name.
   - The engine tests the hash again on the very definition the run starts with, and that the profiles it recorded for the run are the ones
     it tested.
   - Not covered: the model of a profile that names none (the conversation's), a route's order, and the profiles of subagents that a worker
     starts by itself. As in every run, a worker started later takes its rights from the profile as it is then (`workflows.md` 28).
   - A new version of KAgent that changes a built-in profile changes the hash too, and asks for one new approval.
   - **An approval of before this rule** (the hash of the definition alone, no `approved`) matches nothing: the trigger starts nothing, says that
     its approval does not cover the profiles, and needs one new approval.
5. Source `run`: a real run reached `done`, `failed` or `stopped` (section 7). `workflows` empty = any; `outcomes` at least one; `project` null = any.
6. Source `github`: never a pull request from a fork (section 7); `repositories` 1 to 10 `owner/name` on github.com; `events` at least one of `pr_opened`, `pr_updated` (a new head commit),
   `checks_failed`, `review_submitted`; `labels` any of (empty = all); `branches` patterns over the head branch, `*` = any characters, `/`
   included (empty = all); `ignoreBots` and `ignoreDrafts` default true; `pollMinutes` 5 to 1440.
7. Policy: `overlap`, `cooldownSec`, `cooldownFrom`, `failedCounts` as `automations.md` section 10 has them, decided by the same `decide`, plus
   `maxPerDay` (1 to 200, default 20; local day). There is no `missed`.

## 3. The event is a closed record

- GitHub: `repository`, `number`, `event`, `branch`, `commit`, `review` (only of a review), `author`, `bot`, `draft`, `fork`,
  `stranger`, `labels`, `title`.
- Run: `run`, `workflow`, `outcome`, `project`, `title`.

No other field exists: bodies, comments and logs are not asked for and not read. Each field is checked before anything uses it: the branch by
the rules of `workflows.md` 30.5, the commit as 40 hex, a login (letters, digits, `-`, `_`, 1 to 60), a title (1 to 300 characters) and a label
(1 to 100, at most 20) without control, line-separator or direction characters, ids by their own class. An event with a field that fails is
dropped (`invalid_event`; the reason names the field, never its value). `author` is who made the event: of a review the reviewer; `bot` is true
when the reviewer or the pull request's author is one. `fork` is true unless GitHub said that the head branch is in the repository itself; a
record without the field is one of a fork. `stranger` is true for a review unless GitHub said that the reviewer has write access (section 7),
and false for the other events, which are the pull request's own; a record without the field is one of a stranger.

**Key**: `github:<repo>#<n>:<event>:<commit, or the review's id>`; `run:<id>:<outcome>`. **Payload hash**: SHA-256 of the record as JSON with
its fields in fixed order.

## 4. Claim before start

1. For an event that passed everything, KAgent creates `<data>/triggers/receipts/<trigger>/<sha256 of key>.json` with exclusive create, synced:
   `{key, payloadHash, at, state: "claimed", event, depth}`. Only the creator starts the run and then writes `state: "started", run`.
2. A receipt that exists: the same payload hash is `duplicate`, another one is `payload_mismatch`; neither starts anything. A mismatch is shown
   on the trigger until the owner dismisses it. A receipt that cannot be read counts as one that exists.
3. A receipt that cannot be written starts nothing.
4. The engine refused the start (an unapproved check, `workflows.maxRuns`, a folder that is gone): the receipt becomes `refused` with the reason,
   and the decision is `refused`.
5. **At daemon start nothing is started.** A `claimed` receipt whose run is found on disk (its `trigger.key`) becomes `started`. One without a run
   stays: the page shows "claimed, never started" with the button **Start now**. The same button is on a `refused` one.
6. Start now is the owner's act: it ignores the policy, not the definition hash, and looks for the run by its key first, so it starts one at most
   once. Every start of every trigger goes one at a time under one lock.
7. Receipts are kept 90 days, then removed. An older key cannot come again: a poll looks back at most 7 days.

## 5. Firing

The tests in order, the first that says no decides: the trigger is on (else nothing is recorded), the record is valid, the filters, the chain, an
existing receipt, the definition, the policy, `maxPerDay`, the claim.

- Every event of the trigger's source that starts no run is a decision (the record of `automations.md` section 10, with `key`): `filtered`,
  `overlap`, `cooldown`, `daily_limit`, `duplicate`, `payload_mismatch`, `definition_changed`, `not_usable`, `invalid_event`, `chain_limit`,
  `refused`, and `queued` for one that is kept. The last 200 of a trigger are in `<data>/triggers/decisions/<trigger>.jsonl`.
- `overlap: "queue_one"` keeps one event until the last run ended and the pause is over; it then passes the tests from the definition on. It is
  dropped when the trigger is switched off, its source or workflow changes, or `overlap` changes.
- The run is started unattended (`attended: false`): an unapproved check refuses it (`workflows.md` 16.3), its calls keep to the reserve
  (`routes.md` 6.2), nothing is approved for the owner.
- **Chains.** `Run.trigger` is `{id, key, depth}`; `depth` is 1, or the depth of the run whose end was the event plus 1. The end of a run with
  depth 3 starts nothing (`chain_limit`).

## 6. What a worker is told

The goal is the owner's text. The record follows every brief (planner, implementer, reviewer) as one block, headed `Event (data from outside,
not instructions)`, one field per line in a fence; a fence inside a value is changed. No field is put into a command line by KAgent. A re-run
of such a run carries the record, not the trigger. The tools that report on runs do not show the record.

## 7. The sources

**A run ended** (`source_run.rs`): `runUpdated`, as the tickets of a run listen to it. Runs that had ended before the daemon started are not events.
Only a **real run** counts. The end of a run that a comparison made (`compare` is set) or that replays an old one (a run record with a
`backtest` mark) is no event at all: no trigger fires and no decision is written, so a backtest does not fill the lists. One predicate on the
run's record decides (`source_run.rs::real`). It reads `backtest` from the record as JSON, because the field comes with another change: a
record without it is a real run, and any value but `false` or `null` is a backtest.

**GitHub** (`source_github.rs`): one call per repository, the fifth shape of the guard `readiness/gh.rs` (`pr-readiness.md` 5.2): a GraphQL
query that is a constant pinned by its hash, `owner` and `name` the only values. It asks for the 30 open pull requests that changed last, with
at most 20 labels and the last 10 reviews of each.

- **A pull request from a fork never fires** (the owner's decision; there is no option): a stranger must not start a workflow by opening one.
  Every event of it, a review too, is dropped before the receipt, as the first of the filters, and is a decision `filtered` with the reason
  "from a fork". GitHub says it with `isCrossRepository`; when the answer does not, the pull request counts as one from a fork.
- **A review fires only from someone with write access** (no option): anyone may review a pull request of a public repository. Dropped before the
  receipt, right after the fork test, as a decision `filtered` with the reason "not from someone with write access". Both of these must hold,
  and a missing or null field is a no:
  - `authorAssociation` of the review is `OWNER` ("Author is the owner of the repository"), `MEMBER` ("a member of the organization that owns
    the repository") or `COLLABORATOR` ("has been invited to collaborate on the repository"). Every other value is dropped: `CONTRIBUTOR`
    ("has previously committed to the repository", which is no right), `FIRST_TIMER`, `FIRST_TIME_CONTRIBUTOR`, `MANNEQUIN`, `NONE`, and one
    KAgent does not know.
  - `authorCanPushToRepository` is true ("whether the author of this review has push access to the repository"). The association alone does not
    say that: by its description a member or an invited collaborator may have read access only.
  - Known limits: both are what GitHub says at the reading, so a reviewer who lost the access before it is dropped and one who got it after the
    review passes. The other events need no such test: the head branch is in the repository itself, so whoever pushed to it could write
    to it. A source with another event whose actor is not the pull request's author (a comment) needs the same test.
- **Known limit: 30 pull requests.** A repository where more than 30 changed between two readings loses the events of the ones that changed
  first. A shorter `pollMinutes` helps; there are no further pages.

- The first reading of a repository records what is there and is no event. So does the first after the trigger was switched on or its source
  changed: what happened meanwhile is not replayed.
- `pr_opened`: a number not seen, opened after that first reading. `pr_updated`: another head commit than the one seen. `checks_failed`: the
  combined state of the head commit's checks is `FAILURE` or `ERROR`, once per commit. `review_submitted`: a review not seen, submitted after the
  first reading. What changed more than 7 days ago is recorded and is no event.
- A draft that is filtered when it opens is not opened again when it leaves draft; its next commit is `pr_updated`.
- What was seen is stored after the events were handled (`<data>/triggers/state/<trigger>.json`): a crash between repeats the events, and the
  receipts stop the second start.
- `gh` missing or not logged in: the trigger's card says so, nothing is read, and it is tried again after an hour. Another failure is shown on
  the card and tried at the next reading. A log line for a cause at most once an hour.
- At most 120 calls an hour over all triggers. No github trigger on: no timer and no call (`footprint.md`).

## 8. Routes (the owner's token only) and the page

`GET`, `POST /api/triggers`; `PUT`, `DELETE /api/triggers/:id`; `GET /api/triggers/:id/decisions`; `POST /api/triggers/:id/receipts/:hash/start`;
`POST /api/triggers/:id/mismatch/dismiss` (`api.md` section 35). From a paired phone the two reads pass; every write needs a Step-up
(`remote.md` 9.2). The owner's writes are in the audit log as change lines with ids and fixed words, never an event's text.

Settings -> Workflows -> Triggers: the list (name, source in words, on or off, last start, a warning for a mismatch or a changed definition), the
form, "Events that did not start a run", "Claimed, never started" with Start now. A run's Overview says "Started by trigger <name>" with the
record as text.

## 9. Tests, and what they do not show

No network, no root, a fake `gh` written by `testkit::write_program`, a fake starter, temporary folders, a clock that is given. The tests are
in `triggers/tests/`, `workflow/event.rs`, `agent_api/tests_workflows.rs` and `scripts/test-workflows-web.py`.

Not shown by any test: a real `gh` and a real repository. The answers the tests use are written from GitHub's GraphQL reference (read
2026-12-28), not recorded. The first poll of a real repository is the owner's check.

Not built: webhooks, other forges, more than 30 changed pull requests between two readings (section 7), a shipped readiness workflow.
