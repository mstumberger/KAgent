# Spec: automations: scheduled tasks (S28)

The tasks module existed (`crates/kagentd/src/tasks/`): reminders and unattended agent
prompts with a schedule in words ("in 20m", "every 30m", "weekdays 08:30"), stored in
`<data>/tasks.json` and run by a 5-second loop, without a spec (its code cited a
`docs/specs/tasks.md` that never existed) and without routes in api.md. This spec is
that spec, extended with what ZCode's automations have: real intervals, cron, a run
policy, delivery channels and a run history.

## 1. Task record (`<data>/tasks.json`, array, atomic write, camelCase)

```json
{
  "id": "task_1a2b3c4d", "title": "Morning health check",
  "what": "Run doctor. If the score is 90 or more reply NOTHING.",
  "kind": "agent",
  "schedule": {"type": "interval", "unit": "day", "n": 1, "at": "08:00", "weekdays": [1,2,3,4,5]},
  "deliver": ["desktop", "session"], "onApproval": "deny", "session": "new", "timeoutMin": 30,
  "enabled": true, "createdAt": "2026-11-24T10:00:00+01:00", "nextRun": "2026-11-25T08:00:00+01:00",
  "lastRun": null, "lastStatus": null, "lastResult": "", "lastSession": "sess_...", "sessionId": null,
  "runs": [{"at": "2026-11-25T08:00:12+01:00", "status": "ok", "durationSec": 42, "sessionId": "sess_...", "result": ""}],
  "policy": {"missed": "catch_up_one", "overlap": "queue_one", "cooldownSec": 1800, "cooldownFrom": "finish", "failedCounts": false},
  "decisions": [], "queuedSlot": null,
  "done": false
}
```

- `policy`, `decisions` and `queuedSlot` are section 10; each is left out of the file when it is the default or empty.
- `contextOff` (`context.md` section 10): what the conversation that added or changed the task by the `tasks` tool leaves out. Every session
  of its runs has it. Left out of the file when empty, shown in the task's JSON, not settable by a request.
- `kind`: `remind` (a notification) or `agent` (a prompt run unattended).
- `schedule` variants, `deny_unknown_fields` on each:
  - `{"type": "once", "at": "<RFC 3339 with offset>"}`
  - `{"type": "interval", "unit": "minute"|"hour"|"day"|"week"|"month", "n": 1..200, "at"?: "HH:MM", "weekdays"?: [0..6], "from"?: "YYYY-MM-DD"}`
    (`at` only for `day` and longer, default `08:00`; `weekdays` for `day` and `week`;
    `from` is the first day of the periods of an interval of several days, of weeks or
    of months, set by the parser; without it the count starts on 1970-01-05)
  - `{"type": "cron", "expr": "<5 fields>"}`
  - `null`: no schedule, run on demand.
- Old records (`At{at}`, `Every{minutes}`, `Daily{time, days}`) load through serde
  aliases.
- `id` is `task_` and 8 hex; `lastRun` is the start of the last run; `session` is `new`
  or `reuse` (default `new`); `timeoutMin` is 1..1440; `delayMinutes` is 1..525600. A
  record or a request that leaves a policy field out gets it from `settings.tasks`
  (config.md section 11). `schedule` is also accepted as the stored object, and under
  its old name `when`.
- `runs` keeps the last 50 runs, with a `running` entry while a run goes; `runsBefore`
  is the count of a file from before the history; a run's `result` is at most 500
  chars; `lastResult` 2000. A record that cannot be read is left out with an error in
  the log and is lost at the next save.

## 2. Schedules (pure: `tasks/schedule.rs`, `schedule/parse.rs`, `cron.rs`; local time)

- In words (the parser, extended): `once` for "in 20m", "at 14:30", "tomorrow 07:00",
  "monday 09:00"; `interval` for "every 30m", "every 2 hours", "every day at 09:00",
  "weekdays 08:30", "mon,fri 18:00", "every 2 weeks on monday 09:00".
- Cron: 5 fields (minute, hour, day of month, month, day of week) with `*`, lists,
  ranges and steps. Detected when the text starts with `cron ` or has four spaces and
  contains `*` or `/`. Day of month and day of week both set means either.
- The tool and the API also accept `delayMinutes` (1..525600). The daemon computes `at`
  from its own clock: the model never does date arithmetic (ZCode's rule).
- `next_run(schedule, after) -> Option<DateTime<Local>>` is computed from `after`,
  never from a finish time. Cron searches minute by minute, within 366 days (a cron
  that matches nothing in that time has no next run); day, week and month intervals
  are computed from their period. A clock time the clocks skipped (spring forward)
  runs an hour later; one that comes twice runs at the first.
- A `once` task whose time passed more than 60 seconds before it could run is not run:
  the run is recorded `missed` and the task is `done`.
- A scheduled run more than 5 minutes late (the daemon was down or busy) is recorded
  `missed` (one entry, for the slot that was due) and skipped; the schedule goes on
  from now. Missed runs are never replayed, unless the task's policy says `catch_up_one` (section 10). "Run now" on a task whose slot is late
  runs it.
- Text that does not parse -> 400 with three examples.

## 3. Runner (`tasks/runner.rs`)

- One loop every 15 seconds: find due tasks (`enabled`, `nextRun <= now`), claim each
  before starting it (set `lastStatus: running` and the next `nextRun`).
- At most `tasks.maxConcurrent` (default 2) unattended turns at once; the rest wait.
- `remind`: a `Notification` to the `deliver` channels (`notify.rs`).
- `agent`: a session per the `session` policy (`new`: a session with origin `task`,
  titled "Task: <title>"; `reuse`: `sessionId`, created on the first run). Prompt:
  "Scheduled task '<title>' runs unattended. Reply with exactly NOTHING if nothing
  needs the owner's attention." plus `what`. Sent with `Via::Task`. The runner waits
  with `wait_idle` for `timeoutMin` minutes, then cancels (status `timeout`); the
  limit of 45 minutes of S17 is gone, and after a timeout or a cancel the runner waits
  5 s more for the turn to end and keeps its partial text.
- Approvals in an unattended run:
  - `deny` (default): the runner answers the card at once (it shows for a moment and
    is resolved as denied, in the audit log too), the call is refused with "unattended
    task: this needs approval on the desktop", and the final message lists what was
    skipped. The same goes for the cards of the subagents and the workflow workers
    the run started (agents.md section 2c), also after the task's turn has ended, until they end; those later ones
    are not in the recorded result.
  - `wait`: the card stays in the UI (and in Telegram when S29 is on) until it is
    answered or `approvalTimeoutSec` passes.
  - Session-scoped allowances (foundations.md section 2) keep allowances given in chat
    out of these runs.
- Result: the final assistant text (at most 2000 chars). A result that is exactly
  `NOTHING` is stored empty and sends no notification. A turn without an answer is
  `failed` ("the agent gave no answer"); a cancelled run sends no notification.
- Delivery: `desktop` (Notifier), `session` (always stored; the session is reachable
  from Tasks and listed in Chat), `telegram` (the paired Telegram chat; nothing while
  the bot is off). Every delivery
  is one log line that says whether the desktop sink is off (`KAGENT_NO_NOTIFY`).
- At daemon start, runs left `running` are marked `failed` ("daemon restarted").
- Events: `tasksChanged` after every save, `taskRun` after every run. The
  `Notice{level: "tasks"}` convention is removed.
- `TaskRunner` is the trait the loop depends on (`send`, `wait_idle`, `cancel`,
  `session`, `deny`, `parent_of`, `open_children`,
  `waiting_cards`, `events`); the tests use a fake and pass the clock.

## 4. Tool `tasks` (group `tasks`; tools.md section 23)

- Actions unchanged: list, add, update, delete, run, pause, resume, done. New: `cancel`
  (a running run) and `history` (the last 10 runs).
- `add`: `{title, what, kind: remind|agent, schedule?: string | delay_minutes?:
  integer, deliver?, on_approval?, session?, timeout_min?, policy?}` (`policy`: section 10, rule 9); `what` is one text or its
  lines (`anyOf`, joined; the S20 trap); `timeout_min` 1..1440; `delay_minutes`
  1..525600; `update` takes the same fields; a key that is not a field is refused.
  `list` is one line per task; `history` the last 10 runs, oldest first.
- Assessment: list and history are read-only; the rest is MUT low without approval,
  except `add` and `update` with a `policy`, which ask every time (section 10, rule 9).
- The description tells the model: give the schedule in words or as cron; for "in N
  minutes" use `delay_minutes`; tasks run without the owner, so a change that needs
  approval is skipped unless the permission mode allows it; prefer `remind` for plain
  notifications.

## 5. API (api.md section 6)

The existing routes (`GET`/`POST /api/tasks`, `PUT`/`DELETE /api/tasks/:id`,
`POST /api/tasks/:id/run`) plus `GET /api/tasks/:id/runs` (`{runs: TaskRun[]}`) and
`POST /api/tasks/:id/cancel`, and `GET /api/tasks/:id/decisions` (`{decisions}`, section 10). `POST /api/tasks` and `PUT` accept `policy`. Every route answers the whole list `{tasks}` (201 for
`POST /api/tasks`), 404 for an unknown id, 409 for a run on a running task. Each task
in a response also carries `scheduleText` (human summary from the parser, for example
"every 30 minutes" or "weekdays at 08:30") and `nextRun`. `when` is still accepted as
the name of the schedule text.

Three routes for the UI: `GET /api/tasks/preview?schedule=<text>`
(`{schedule, scheduleText, nextRun}`, 400 when the text does not parse),
`GET /api/tasks/templates` (`{templates: [{id, title, what, kind, schedule,
scheduleText}]}`) and `POST /api/tasks/templates/:id` (201, `{tasks}`: the task of the
template, paused).

## 6. UI: Tasks tab (`web/src/views/Tasks.tsx`, `views/tasks/*`)

- Form: schedule presets as chips (In ..., Every ..., Daily, Weekdays, Weekly, Custom),
  a free-text field for words or cron, and a "Runs: <scheduleText>" preview from the
  daemon's parse (`GET /api/tasks/preview`, so it cannot disagree with what is
  stored); delivery checkboxes; approval policy; session policy; the time limit of a
  run in minutes (`timeoutMin`, 1..1440, shown with the default of `settings.tasks`). A
  policy field the owner does not touch is left out of the POST, and the daemon takes
  `settings.tasks`.
- Settings: the defaults of `settings.tasks` have the page Automations (`tasks`,
  `ui-settings.md` section 3).
- Form, under the schedule (only when there is one; section 10): "If a time is missed: skip it / run once when possible", "If the last run
  still goes: skip this time / run once after it", "Wait at least N minutes after the last run started / finished", "A failed run counts".
- Row detail also lists "Times that did not run": the last 10 decisions with time, decision, reason and the run when there is one.
- Row detail: history of the last 10 runs (time, status, duration, result, open
  session) and Cancel while a run is active.
- Status pills: running, ok, failed, missed, timeout, cancelled.
- Templates (`GET /api/tasks/templates`), shown while there are fewer than three
  tasks. Each adds a paused task:
  - Morning health check: weekdays 08:00, agent: "Run doctor. If the score is 90 or
    more reply NOTHING, otherwise summarize what lowers it."
  - Disk report: every monday 09:00 (weekly: `monday 09:00` alone is a single run),
    agent: "Report disk usage per filesystem and the three largest folders in the home
    directory."
  - Heartbeat: every 30 minutes, agent: "Check open alerts and failed units. Reply
    NOTHING when there is nothing new."

## 7. Tests (no root, no network; no wall-clock waits)

- Schedule parser table: the words of section 2 and cron strings -> schedule; bad
  strings.
- `next_run` for each type with a fixed `now`: month lengths, a daylight-saving day
  (Europe/Ljubljana, spring forward), no drift over three runs (computed from the
  scheduled time), `once` in the past -> missed, 6 minutes late -> missed,
  `delayMinutes` from a fixed clock.
- Storage: old record shapes load through the aliases; round trip; an unknown schedule
  field is rejected; an unreadable record is left out.
- Runner, with the `TaskRunner` trait and a fake: the NOTHING rule; a timeout cancels;
  approval policy `deny` versus `wait`, for the run and for its subagents; the concurrency limit; `reuse` keeps one
  session; startup marks stale runs failed.
- API: validation errors for a bad schedule and an unknown policy value.
- End to end, by hand with a test daemon (a temporary `KAGENT_HOME`, the tray and
  notifications off, only while the owner's daemon is stopped): scenario S28 items 3
  to 6.

## 8. Kind `workflow` (v0.0.3, `workflows.md` section 12.4)

A task of kind `workflow` starts a run of a workflow definition at its time: no model turn, it ends when the run has started (`started run_x`, or
`skipped: ...` while a run of the same schedule still goes, or `failed` with the reason). It has a `workflow {name, project}` field, `what` is the goal,
the id is `task_wf_<name>`. A skipped time also writes a decision (section 10). Only the owner's routes of Settings -> Workflows make, change and remove it; the Tasks routes and the `tasks` tool change its
switch only (the tool cannot even resume or run it), and the Tasks page lists it with "Open Workflows". It does not count against `tasks.maxConcurrent`.

## 9. Kind `self`: the self queue (v0.0.3, `factory.md` section 10)

One built-in task, `task_self_queue` (key `self-queue`), kept from `settings.selfQueue` like the weekly health check: no model turn, it calls
the daemon's self queue (the week's session review, then plans of the accepted `self` tickets; nothing is built) and ends with its one-line
result. It is OFF by default. Unlike every other task, a slot that is late is run while the weekend of that slot lasts (Saturday 00:00 to
Monday 00:00), not recorded `missed`; the queue's own file makes sure a weekend runs once. It does not count against `tasks.maxConcurrent`.

## 10. Policy and decisions (`tasks/store/policy.rs`)

A task says what to do with a time that cannot simply start a run, and every time that was due and did not start one is kept with the reason.

1. A task may carry `policy {missed, overlap, cooldownSec, cooldownFrom, failedCounts}`. A field that is left out has its default:
   `skip`, `skip`, `0`, `start`, `true`, which is the behaviour of a task without a policy. A policy that is given replaces the whole policy.
   An unknown field or value is refused. A built-in task has no policy (a policy on one is refused). A to-do may carry one; it has no effect.
2. `missed` (a time more than 5 minutes late, a `once` more than 60 seconds): `skip` records it and does not run it; `catch_up_one` starts ONE
   run at the next pass, however many times were missed, if the oldest missed time is at most 24 hours old (the constant `CATCH_UP_WINDOW`;
   there is no setting). Older: nothing runs, the run history says `missed` as before and the decision is `too_old`. A caught-up run is a
   normal run; its decision `caught_up` says in `count` how many times it stands for.
3. `overlap` (a time that comes while the last run still goes): `skip` does not run it; `queue_one` keeps it (`queuedSlot`, at most one) and
   starts it when the run has ended, however late. A further time that comes while one is kept is an `overlap`. For a task of kind `workflow`
   "the last run" is the workflow run of this schedule that is not final; with `skip` the start is tried and skipped as section 8 says
   (run status `ok`, result `skipped: ...`), and the decision is written beside it. There is no run status of its own for a skip.
   A time that comes while a run of the task itself still goes is never `missed`. With a policy that is not the default it is decided at
   once. A task without a policy behaves as before there were policies: the time waits while it is on time (section 2) and runs if the run
   ends by then; when the run goes longer, the time is recorded as an `overlap` and used up. Such a time was recorded `missed` in the run history before; it is now only the `overlap` decision.
4. `cooldownSec` (0 to 604800, 0 = none): a time that comes sooner than this after the last run is not run. `cooldownFrom` is the moment
   counted from, `start` or `finish` of the last run (a run without a finish: `finish` means the time is not run). `failedCounts: false`: a
   last run that ended `failed`, `timeout` or `cancelled` (a workflow run: `failed` or `stopped`) starts no cooldown. A kept (`queued`) time
   waits for the end of the cooldown and is not dropped by it.
5. The order of the tests for a due time: disabled or done (not due at all), missed, overlap, cooldown. The first that says no decides. The
   decision is a pure function of the clock it is given (`decide`), and `TaskStore::claim`, the one place a scheduled run starts, asks it.
6. Every due time that does not start a run is one decision record `{at, slot, decision, reason, count?, run?}`: `at` when it was decided,
   `slot` the time that was due, `reason` at most 200 characters. `decision` is one of `missed`, `overlap`, `cooldown`, `too_old`,
   `not_usable` (the workflow is gone or invalid), `refused` (the engine's own sentence, for example `workflows.maxRuns`), and, though a
   run follows, `queued` and `caught_up`. The last 100 of a task are kept. A time is decided once: the next `nextRun` is set when the
   decision is written.
7. "Run now" ignores the policy and records no decision. A kept time is dropped when the task is paused or marked done, its schedule changes,
   or `overlap` is no longer `queue_one`; a paused task keeps nothing to replay.
8. `missed` stays a run status as before, and is also a decision.
9. The `tasks` tool (section 4): `list` shows a policy that is not the default, `history` the last 5 decisions under the runs; both are
   read-only. `add` and `update` may set `policy` (`{missed, overlap, cooldown_sec, cooldown_from, failed_counts}`), and every such call
   asks the owner with an approval card that names the task and the whole policy it would have: in every permission mode, `full` included,
   never covered by an "Always" rule or a session allowance (the card offers none). It is refused before any card where no owner can
   answer (a scheduled task, a workflow, a subagent, an outside agent, Telegram); from voice it is asked out loud. A denied card changes
   nothing. A call that would be refused anyway (bad policy, a built-in task, a workflow schedule) is refused before the card. The tool
   cannot change a workflow schedule's policy: that is the owner's Schedule card.
10. API: `GET /api/tasks/:id/decisions` answers `{decisions}`, oldest first. `POST /api/tasks` and `PUT /api/tasks/:id` accept `policy`.
    `PUT /api/workflows/:name/schedule` accepts `policy` (left out: kept), and the schedule it answers carries `policy` and the last 10
    `decisions`.

Tests: the table of `decide` (every policy with a late and an on-time slot, the 24 hour edge, cooldown from start and finish, failed runs),
the claim with a fixed clock (overlap recorded as overlap, one kept time, catch up for three missed times, one decision per time, the last
100), the scheduled workflow (skip, not usable, refused), and in the real agent: the card is asked, an allowance does not cover it, an
unattended call is refused, a denied card changes nothing.
