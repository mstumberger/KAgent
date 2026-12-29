# Pull request readiness (OH-6, v0.0.3, security work)

KAgent watches a pull request that one of its runs pushed, with the owner's own `gh` login and READ ONLY, and tells the owner once when it
is ready to merge or what is still in the way. Off by default. Built and tested on fakes only: section 11 lists what only a real `gh`
can show.

Sources: the `gh` manual pages and GitHub's GraphQL and REST reference, read 2026-12-23 (the facts file of the plan). A point marked
UNVERIFIED is not on any page read.

## 1. What and why

After a run's push step (`workflows.md` section 30) the owner opens the pull request by hand (no forge is set up, section 30.13). Then
the owner waits for checks, reviews and conflicts. KAgent can read that state and say "ready" or "blocked: 2 required checks fail" so
the owner does not have to look.

Standing rules, never broken by any setting:
- KAgent never merges, pushes, comments, approves, requests changes, resolves a thread, enables or disables auto-merge, marks a draft
  ready, updates a branch or reruns a check. Nothing in this feature writes to GitHub.
- It reads with the owner's own `gh` login, never with a token from the daemon's environment, and never prints, reads or stores a token.
- It is off by default (`workflows.prReadiness.enabled: false`).

## 2. Threat model, in plain words

- **GitHub's text is a stranger's.** Check names, workflow names, branch names, enum strings and `gh`'s error messages can be written by
  anyone who can open a pull request or push a workflow. They are data: parsed strictly, cleaned, cut, shown as text, never followed,
  never put into a later command and never shown to a model.
- **A model or a web page must not start a watch or choose a number.** Only the owner's click starts one, and the number must belong to
  the branch KAgent itself pushed (section 4). A number seen in GitHub's text is never used to start one.
- **The token must never be printed.** `gh auth token` and `gh auth status --show-token` print it; `GH_DEBUG=api` logs HTTP traffic and
  the page does not say whether the Authorization header is redacted (UNVERIFIED). None of these can be built (section 5).
- **An environment variable would switch accounts or hosts.** `GH_TOKEN` and `GITHUB_TOKEN` "override stored credentials"; `GH_HOST` and
  `GH_REPO` change where `gh` goes. The child's environment is cleared (section 5.3). `GH_CONFIG_DIR` only says where the owner's own login
  lives; it is passed when it is a plain absolute path (section 5.3).
- **gh's own default host.** Without `--hostname`, `gh api` uses the host its config names as the default, not github.com (api.go, read
  2026-12-23). So every argv names github.com itself (section 5.2): no config, variable or login change can send a call elsewhere.
- **A planted `gh`.** A `gh` that another user or a shared group can write is refused (the trust rule of `local-models.md` section 13.1).
- **Writing commands.** The guard is an allow-list of five exact argv shapes (the fifth is the poll of the event triggers). There is no function that takes free arguments.

## 3. The setting

`settings.workflows.prReadiness = {enabled: false, maxDays: 7}` (`config.md` section 17).
- `enabled`: whether a watch may be started and whether watches are read. Off: no `gh` call at all; active watches pause (`off`).
- `maxDays`: 1 to 30; a watch ends `timeLimit` that many days after its start. Outside the range the settings file is invalid:
  `prReadiness.maxDays must be between 1 and 30, not N`. An unknown key fails.
- No interval, cap or host setting: those are constants (section 7), so nothing can turn the pace up.
- Protected: all of `workflows` is protected from the `settings` tool (`settings_tool/keys.rs`), and the settings routes refuse an agent token.

## 4. Starting, verifying and ending a watch

**Start: only the owner's click** on a pushed task's pull request block, with the number or the link typed or pasted. The route checks,
in this order, and refuses with one sentence at the first that fails:
1. the setting is on;
2. the run exists;
3. the task has a push entry in state `pushed` whose `facts.branch` passes the forge's branch check (`forge::plain_branch`);
4. `facts.host` is exactly `github.com`;
5. `facts.path` gives a repository by `Repo::from_push_path` (section 5.1);
6. the input is digits only (`^[1-9][0-9]{0,8}$`) or exactly `https://github.com/<owner>/<name>/pull/<digits>` with owner and name equal
   (ASCII case-insensitive) to the push record's;
7. fewer than 10 watches are active;
8. that task is not already watched (an ended watch is replaced).

No model, tool, agent token, MCP client, Telegram, hook, workflow step or web page can start one.

**Every reading verifies the number** (not only the first: a stricter check). `number` must echo the asked number, `isCrossRepository`
must be false and `headRefName` must equal `facts.branch` byte for byte. Any mismatch ends the watch with `notKagents` and nothing more
is read. A `headRefOid` that differs
from the sha KAgent pushed is not a mismatch (the owner may have pushed on top): it is the note `headMoved`.

**Ends:** `state` MERGED (`merged`) or CLOSED (`closed`); `maxDays` after the start (`timeLimit`); the owner's Stop (`stopped`);
`notKagents`; three readings in a row that say "not found" (`notFound`). Ready does not end a watch: a new review can block it again.

**Pauses** (the record is kept; it goes on by itself when the cause is gone, or on the owner's Check now): the setting is off (`off`);
`gh` missing or refused by the trust rule (`ghMissing`); not logged in (`notLoggedIn`); rate limited (`rateLimited`, with a time);
12 errors in a row (`errors`).

**Store:** `<data>/readiness/watches.json`, `{schemaVersion: 1, watches: [...], pauseNotified, callTimes: [...]}`, written atomically
with private mode (`callTimes`: the times of the `gh` calls of the last hour, written before each call starts, so the cap of section 7
holds across a restart and a crash); a save that fails is logged once until one works again; an unreadable
file is logged and kept aside as `watches.json.bad`, never deleted. **Audit:** the owner's start and stop and every end write a change
line `{readiness: {run, task, repo, number, state: "watch" | "stop" | "ended", code}}` with fixed codes only, never GitHub's words.

## 5. The `gh` calls (`crates/kagentd/src/readiness/gh.rs`)

The program is the absolute path `find_binary("gh", ..)` resolves from the daemon's PATH at each call (a file check, no spawn); `Missing`
or `Refused` pauses with `ghMissing` and the reason. Never through a shell.

### 5.1 The only values that vary

- `Repo {owner, name}`, made only by `Repo::from_push_path(path)` (one leading `/` and one trailing `.git` trimmed, exactly two segments)
  or `Repo::parse("owner/name")`. Owner: `^[A-Za-z0-9][A-Za-z0-9-]{0,38}$`. Name: `^[A-Za-z0-9._-]{1,100}$`, not starting with `-` or `.`.
  Stricter than GitHub may need (its naming rules were not read): a real repository that is refused is widened in review, never loosened
  to free text. Shown as `owner/name`.
- `PrNumber`: 1 to 999999999, printed in decimal.
- Nothing else: no cursor, no head sha, no branch and no text from GitHub ever goes into an argument. So review threads past 100 are not
  paged (the reason `threadsMore`).

### 5.2 The table

| Call | argv after the program |
|---|---|
| AuthStatus | `auth status --hostname github.com` |
| View | `pr view <n> -R github.com/<owner>/<name> --json number,state,isDraft,isCrossRepository,headRefName,headRefOid,baseRefName,mergeable,mergeStateStatus,reviewDecision,autoMergeRequest` |
| Checks | `pr checks <n> -R github.com/<owner>/<name> --required --json name,state,bucket,workflow` |
| Threads | `api --hostname github.com graphql -f query=<the query> -f owner=<owner> -f name=<name> -F number=<n>` |
| Pulls (`triggers.md` section 7, no watch uses it) | `api --hostname github.com graphql -f query=<the pulls query> -f owner=<owner> -f name=<name>` |

- The host is in every argv: `-R` takes `[HOST/]OWNER/REPO` ("Select another repository using the [HOST/]OWNER/REPO format", the manual
  of `gh pr view` and `gh pr checks`), and `gh api --hostname` is "The GitHub hostname for the request". The run-time check accepts only
  these shapes: the host-less ones of the first version (`-R <owner>/<name>`, `api graphql` without `--hostname`), another host, a host
  in another case and `--hostname` in another place are refused before a process starts. `auth status --hostname github.com` already
  named it.

The query, verbatim (a constant, its SHA-256 pinned by a test):

```
query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){reviewThreads(first:100){pageInfo{hasNextPage} nodes{isResolved isOutdated}}}} rateLimit{remaining resetAt cost}}
```

The pulls query, verbatim (a constant too, pinned the same way; every field, argument and enum value is in GitHub's GraphQL reference, read
2026-12-28; it asks for no body, comment, log or check name; a test compares both queries here with the constants):

```
query($owner:String!,$name:String!){repository(owner:$owner,name:$name){id pullRequests(states:[OPEN],first:30,orderBy:{field:UPDATED_AT,direction:DESC}){nodes{number title isDraft isCrossRepository headRefName headRefOid createdAt updatedAt author{__typename login} authorAssociation labels(first:20){nodes{name}} statusCheckRollup{state} reviews(last:10){nodes{id submittedAt authorAssociation authorCanPushToRepository author{__typename login}}}}}} rateLimit{remaining resetAt cost}}
```

- Every field of the two `--json` lists is on the documented lists of `gh pr view` and `gh pr checks`. `statusCheckRollup` is left out
  (the exact keys `gh` prints for it are not documented: UNVERIFIED), and so is `link` (KAgent builds the link from validated parts).
- `-f` (raw string) for owner and name, `-F` (typed) only for the integer: a typed field reads a file when its value starts with `@`
  (UNVERIFIED, not in the facts read), and owner or name can never start with `@` anyway.
- `gh api graphql` always POSTs; for GraphQL that is only transport, so the guard is on the text: before every spawn the runner checks
  that the query starts with `query(`, holds neither `mutation` nor `subscription` in any case, has balanced braces and has exactly the
  pinned SHA-256. Any other text is refused before a process starts.
- AuthStatus never takes `--show-token`, `-t` or `--json`. Its stdout and stderr are not read at all (they go to nowhere); only the exit
  code counts: 0 logged in, anything else not. It runs before the first poll after a start or a pause, and after an exit 4; never on every poll.
- Before every spawn the whole argv is checked again against these five shapes (defence in depth).
- **Never built**, by construction and by test: `auth token`, `--show-token`, `-t`, `auth login|refresh|logout|setup-git`,
  `pr merge|review|comment|edit|close|reopen|ready|update-branch|create|checkout|lock`, `run *`, `workflow *`, `api` with `-X`,
  `--method`, `--input` or a REST path, `stack *`, `extension *`, `alias *`, `config *`, `repo *`, `--watch`, `--web`/`-w`, `-q`/`--jq`,
  `--template`.

### 5.3 Environment

`env_clear()`, then only these from the daemon's environment when set: `HOME`, `XDG_CONFIG_HOME` (where `gh` keeps its login when
`GH_CONFIG_DIR` is not set), `XDG_RUNTIME_DIR` and `DBUS_SESSION_BUS_ADDRESS` (the keyring, if `gh` keeps the token there: UNVERIFIED), and
`GH_CONFIG_DIR` ("the directory where gh will store configuration files") when it is an absolute path in UTF-8 without control
characters. It is passed because it is the owner's own pointer to their own login, a path and not a secret, and it decides no more than
`HOME` and `XDG_CONFIG_HOME` already do; dropping it would make `gh` look for a login where there is none. It cannot change the host
(section 5.2). A `GH_CONFIG_DIR` that fails the check is dropped, and a failed login then pauses with a text that names it (never its
value): "gh found no login, and GH_CONFIG_DIR in KAgent's environment is not passed to gh because it is not an absolute path without
control characters".
Fixed values: `PATH=/usr/local/bin:/usr/bin:/bin`, `LC_ALL=C`, `GH_PROMPT_DISABLED=1`, `GH_NO_UPDATE_NOTIFIER=1`, `NO_COLOR=1`,
`GH_TELEMETRY=false`, `DO_NOT_TRACK=1`. So `GH_TOKEN`, `GITHUB_TOKEN`, `GH_ENTERPRISE_TOKEN`, `GITHUB_ENTERPRISE_TOKEN`, `GH_HOST`,
`GH_REPO`, `GH_DEBUG`, `DEBUG`, `GH_PAGER`, `PAGER`, `EDITOR`, `GH_EDITOR`, the proxy variables and everything else are
gone. The runner takes the base environment as a parameter, so a test passes a hostile one.

### 5.4 Limits and errors

Counted spawns (`footprint::tokio_command`), stdin null, killed when dropped, cwd `<data>/readiness/cwd` (an empty folder of mode 0700
KAgent makes: no repository's `.git` is read; when it cannot be made, for example in a data folder KAgent cannot write, the daemon
still starts: the error is logged once and every call answers like a `gh` that cannot be used, `ghMissing`, and the card's "gh:" line
says "not used: KAgent could not make its own empty folder for it (<path>): <error>"), 30 s per call, stdout at most 256 KiB, stderr at most 8 KiB kept. A larger stdout is the
error `tooLong` and a timeout is `timedOut`: never a cut answer parsed as complete. One `gh` child at a time across all watches.

Exit codes (the general table of `gh`): 4 means not logged in for every call. View and Threads: 0 is an answer, anything else an error.
Checks: 0, 1 and 8 ("checks pending") are all an answer and stdout is parsed (that 1 means a failing check is not stated: UNVERIFIED).
**No checks to report.** gh's source (checks.go, read 2026-12-23) returns an error before any output when there is nothing to report:
`no checks reported on the '<branch>' branch` (no checks at all) or, with `--required`, `no required checks reported on the '<branch>'
branch`; stdout stays empty and `--json` writes nothing. The exit code is not set there; the exit-codes page says 1 "if a command fails
for any reason" (UNVERIFIED on a real run, and so is that the line goes to stderr). So a Checks call with exit 1, an EMPTY stdout and a
stderr that is exactly one of those two lines (one line, the fixed words at its start and `' branch` at its end, a branch of at least one
character between them that is not read or interpreted) is an empty list: "no required checks". Anything else stays as before: another
message, a non-empty stdout, another exit code, or the line on another call is never this case. An
error is classified from lowercase stderr: `rate limit` -> `rateLimited`; `could not resolve` or `not found` -> `notFound`; else `error`.
These phrases are not documented (UNVERIFIED): a wrong guess only changes the label; the backoff still applies.

stderr is never written to the log. It loses its terminal escape sequences, passes KAgent's redactor and a scrub of GitHub token shapes
(`gho_`, `ghp_`, `ghs_`, `ghu_`, `ghr_`, `github_pat_`), is flattened to one line and cleaned and cut to 300 characters
(`clean_line`), and is kept only as the watch's `lastError` for the owner's page. Logs carry the fixed code only.

## 6. Untrusted text

- Enum strings map to fixed enums; anything else is `Unexpected` (never ready); its raw value is kept for the page only when it matches
  `^[A-Z_]{1,40}$`. A missing required field makes that reading unreadable (a refusal of that reading), never a panic or a default.
- Check and workflow names: `clean_line(.., 80)`, at most 10 kept, then "+N more"; shown on the page as text, never as markup or a link.
- `headRefName` is compared, never stored and never shown (the page names the pull request by its repository and number). `baseRefName`
  is kept cleaned (120) as the watch's `base` in the answer of `GET /api/readiness`; the page does not show it.
- `headRefOid` is kept only when it is 40 or 64 lowercase hex characters, else the reading is unreadable.
- **A model never sees GitHub's text.** It gets one code-made sentence per watch (section 9): repository (validated), number, KAgent's
  task id, the verdict word, the reasons as fixed phrases with counts, the time of the reading. Notices use the same fixed sentences.

## 7. Verdict, UNKNOWN and pace

A poll reads View, then (when `state` is OPEN) Checks and Threads, serially. The verdict is made by code from the three readings:

1. `state` MERGED ends `merged`, CLOSED ends `closed`; no other call is made.
2. Reasons (fixed codes):
   - blocking: `conflict` (`mergeable` CONFLICTING or `mergeStateStatus` DIRTY), `behind` (BEHIND), `checksFailing` (a row with bucket
     `fail` or `cancel`, with the cleaned names), `changesRequested` (`reviewDecision` CHANGES_REQUESTED), `threads` (nodes with
     `isResolved` false; outdated ones count too: how `isOutdated` relates to `isResolved` is not documented), `threadsMore` (`hasNextPage`:
     more than 100 threads, not all read), `blockedByRule` (BLOCKED and no other reason found);
   - waiting: `draft` (`isDraft`; never the deprecated DRAFT value), `checksPending` (bucket `pending`, with the count), `checksUnreadable`
     (stdout not a JSON array of rows, or the call failed; an empty array `[]` and the "no checks reported" answer of section 5.4 are
     "no required checks", not unreadable), `reviewRequired` (REVIEW_REQUIRED), `computing` (`mergeable` or `mergeStateStatus` UNKNOWN), `unexpected`
     (an enum value not in the list, or the thread answer unreadable);
   - notes, not reasons: `headMoved`, `autoMerge` (`autoMergeRequest` not null: "auto-merge is already on"; never touched),
     `nonRequiredFail` (UNSTABLE), `noRequiredChecks` (the checks were read and there are none: "it has no required checks").
   - Buckets `pass` and `skipping` are green.
3. `blocked` when any blocking reason; else `waiting` when any waiting reason; else `ready` when `mergeable` is MERGEABLE,
   `mergeStateStatus` is CLEAN, HAS_HOOKS or UNSTABLE and `reviewDecision` is APPROVED or null (null when no review rule applies is
   UNVERIFIED); else `waiting` with `unexpected`. With no required checks the verdict rests on the other readings (the review
   decision, the mergeable state, the merge state and the draft flag) and its sentence says so in plain words: "owner/name #12 is ready
   to merge: it has no required checks, no conflict, no open review thread. KAgent does not merge it." It never says checks passed.
4. The status key ("never twice for one state"): SHA-256 of the head sha, the verdict and the sorted reason codes, with the failing
   check names but without the pending count (3 -> 2 is not news).

**UNKNOWN** ("still being calculated"; the REST page says to resubmit "after giving the job time to complete" and gives no delay): a
reading with `computing` is read again at the normal pace, never sooner. Consecutive `computing` readings are counted; from 5 on the
phrase is "GitHub has not said whether it can merge after N readings". It never becomes ready while unknown and never notifies.

**Pace** (constants): at most one poll per watch every 2 minutes; at most 120 `gh` calls in any rolling hour across all watches (a poll is
3 calls; under 3% of the documented 5000 an hour); at most 10 active watches; one poll and one call at a time. Errors in a row `e`: the
next poll after `min(2 min * 2^e, 30 min)`; at 12 the watch pauses `errors` with one notice. Rate limited (stderr), or
`rateLimit.remaining` under 200: every watch pauses until `rateLimit.resetAt` when known and in the future (at most 61 minutes), else
15 minutes, doubling to 60 on a repeat; no retry while limited. Not logged in: every watch pauses `notLoggedIn`; AuthStatus is tried again
after 30 minutes or on Check now. Three `notFound` in a row end the watch. Idle costs nothing: with the setting off or no active watch no
timer runs. At daemon start the first watch is due 30 s after start, never all at once. The call times are stored (section 4), so a
daemon that starts again counts the calls of the last hour it made before.

**A clock set back** never silences a watch. Each step brings back what lies further ahead than any wait KAgent sets: a `next_at` later
than the longest backoff (30 minutes) is due one interval (2 minutes) from now; a pause that ends later than the longest pause (61
minutes) ends 61 minutes from now; a reading time in the future counts as now (so Check now waits at most its minute); a stored call time
in the future counts as now (it still counts for an hour, and cannot hold the cap full for the day the clock was set back). A watch is
still read at most once per interval.

## 8. Pages, notices and routes

- **Run page**, inside a pushed task's pull request block. Setting on, not watched: a field "Pull request number or link" and **Watch**,
  with the line "KAgent reads it with your gh login and never merges". Watched: the verdict word (Ready, Waiting, Blocked, Paused,
  Ended), the reasons as fixed sentences, the failing check names as text, the notes, "checked N min ago", the short head sha, the link
  `https://github.com/<owner>/<name>/pull/<n>` built by KAgent, **Check now**, **Stop watching**, and `lastError` in a small block when
  there is one. Ended: the reason and **Watch again**. Setting off: "Watching pull requests is off (Settings -> Workflows -> Publishing)".
- **Settings -> Workflows -> Publishing**, card "Pull requests": the switch "Watch a run's pull request with your gh login, read only (KAgent never
  merges)", days 1 to 30, the state of `gh` (found at a path, not installed, not used and why), the calls used of 120 this hour.
- **Notices**, key `readiness:<run>/<task>` (the watch's id), button "Open run". Sent only when the status key changes to a `ready` or `blocked` verdict,
  when a watch ends (not on the owner's own Stop), and once per pause cause (key `readiness:gh`, with a recovery notice). Never per poll,
  never for `waiting`. The last notified key is stored, so a restart does not repeat one. Fixed texts, for example "owner/name #12 is
  ready to merge: required checks pass, no conflict, no open review thread. KAgent does not merge it." and "owner/name #12 is blocked:
  2 required checks fail; 1 review thread is not resolved.".
- **Routes**, owner token only (`api.md` section 33): `GET /api/readiness`, `POST /api/runs/{id}/pulls/{task}/watch`,
  `POST /api/runs/{id}/pulls/{task}/watch/check`, `DELETE /api/runs/{id}/pulls/{task}/watch`. Answers pass the redactor.

## 9. What a model can read

`workflow_status` has the optional property `pull_requests: boolean` (with `run`): the stored sentences of that run's watches (section 6).
It never starts a `gh` call. Refused at execution when the setting is off ("watching pull requests is off"), and the run must be one the
session may see. No new tool, nothing in `/api/agent/*`, MCP, Telegram or voice beyond what the Brain's tool gives. A model's fresh call
would spend the owner's GitHub budget on a stranger's prompt; the stored status is at most a few minutes old and says its age.

## 10. Tests (all on a fake `gh` and fixtures written from documentation, not recorded)

The fake `gh` is written with `kagent_core::testkit::write_program`; it records each argv (one argument per line, then `--`), its
environment, its working folder and its stdin into its own folder and prints the answer its folder's `scene` file names (never from an
environment variable: the runner clears it).
- The guard: every call has exactly its documented shape and names github.com; the host-less shapes of the first version and any
  other host are refused before a spawn; `GH_HOST`, `GH_REPO` and the token variables, set one at a time, never reach the fake;
  `GH_CONFIG_DIR` reaches it only as a plain absolute path; hostile owners, names and numbers are refused and every accepted argv element
  is a constant or a validated value; no argv holds a word of the never-built list; the query is a read and pinned, and any other text is
  refused at run time before a spawn; the environment is cleared but the login folders; cwd is the empty folder and stdin is empty; a slow
  `gh` is killed and a long answer refused; exit codes and stderr are classified; stderr is redacted (a planted token never appears),
  cleaned and cut; a `gh` others can write is not used and a missing one says so; AuthStatus output is never read.
- A source walk: only the guard names the `gh` program for readiness, no other readiness source starts a process, and the token commands,
  the GraphQL call and the merge mutation appear in no other non-test source. The code of no source (comments and the inline test module
  left out, so a list of what is dropped is allowed) names `GH_DEBUG` or a `GH_` variable for a child but `GH_PROMPT_DISABLED`,
  `GH_NO_UPDATE_NOTIFIER` and `GH_TELEMETRY` (and `GH_CONFIG_DIR` in the guard only).
- **The other `gh` caller is the time tracker** (`tracker/evidence/gh.rs`, time-tracker.md K3): it reads the owner's own pull requests as
  evidence of work. The walk lists it as the one exception and pins it: its only `gh` commands start `auth status` and `search prs`, each
  as a literal argv (an argv built elsewhere is a finding), and its runner (`tracker/evidence/sys.rs`) clears the environment before a
  program starts. A new command or a runner that inherits the environment fails the walk.
- The readings and the verdict: the documented mapping row by row; ready needs every part; UNSTABLE with green required checks is ready
  with a note; UNKNOWN never becomes ready and is counted; an unexpected enum is never ready; empty checks vs unreadable ones; outdated
  threads count and more than 100 block; merged and closed end; the key; hostile names never reach the sentence; a bad head sha; auto-merge
  is a note only.
- Later parts: the watches, the scheduler and its pace with a fake clock, the routes, the tool and the pages.

## 11. Not verified (only a real `gh` login on a real repository can show these)

1. That a cleared environment still finds the login (config file vs keyring over D-Bus).
2. The exact JSON `gh pr view --json ..` and `gh pr checks --required --json ..` print; its exit code when a check fails.
   **On a repository without branch protection** (no required checks) and on one with no checks at all: that `gh pr checks <n>
   -R github.com/<owner>/<name> --required --json name,state,bucket,workflow` exits 1, prints nothing on stdout and the line `no required
   checks reported on the '<branch>' branch` (or `no checks reported ...`) on stderr, and that the watch then says "ready to merge: it has
   no required checks". Read from gh's source, never run.
3. That the pinned query is accepted, its point cost, and the format of `rateLimit.resetAt`.
4. The stderr phrases for rate limit and not found; the `mergeStateStatus` of an upper pull request of a stack.
5. `-f` raw and `-F` typed fields as described.
6. That no alias or extension of the owner's shadows `pr`, `api` or `auth`.
7. A fine-grained token: whether checks are readable at all.
8. That the owner's `gh` takes `-R github.com/<owner>/<name>` on `pr view` and `pr checks`, and `--hostname github.com` before the
   endpoint `graphql` (the manual documents both flags; the order of a flag before the endpoint was not run).
9. That a login kept in a moved `GH_CONFIG_DIR` is found by the child with that variable passed.

## 12. Not built

- A worker turn that fixes CI or answers reviews (it needs a push and comments): a later OH-6c with its own security plan.
- Watching a pull request KAgent did not push; GitHub Enterprise or any host but `github.com`; GitLab.
- Setting a run's ladder rung `merged_by_owner` from GitHub's answer.
- `gh stack view`, `gh event listen`, `--watch`, `--cache`, webhooks.
- Hardening the time tracker's own `gh` calls (they keep the daemon's environment): a separate fix.
