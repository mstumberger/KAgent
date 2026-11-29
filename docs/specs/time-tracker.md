# Spec: the time tracker (K1 and K2)

Milestone: v0.0.3. Item "Time tracker (optional)" of `docs/TODO.md`. Built here: K1 (live recording) and K2 (attribution, the switching
question, breaks). Not built here: K3 (evidence from other tools), K4 (Jira, the Time view), K5 (the 16:00 review and logging), K6 (Slack,
M365). Nothing in K1 or K2 writes to Jira or to any outside service, and nothing reads a browser's history or another tool's files:
only what the desktop reports about the focused window, and, for a terminal, the folder and git branch of its own foreground process.

The words (`GLOSSARY.md`): **Activity**, **Block**, **Current ticket**, **Work folder**, **Time tracker**.

## 1. Privacy rules (the main requirement; each has a test)

| # | Rule | Enforced in | Test |
|---|---|---|---|
| P1 | Off by default (`tracker.enabled` false). Nothing is sampled and nothing is stored while it is off (the database is an empty file made at the start). | `engine.rs` | `off_by_default_samples_nothing` |
| P2 | The whole `tracker` section is a protected key of the `settings` tool: the agent cannot set it, and `get` does not show it. | `settings_tool/keys.rs`, `settings_tool.rs` | `the_agent_cannot_switch_the_tracker_on_or_read_it` |
| P3 | Nothing is recorded while the screen is locked, while the session is idle, after a suspend, while paused, or outside the work hours (unless the owner started it by hand). The window is not even read then. | `engine.rs` | `nothing_is_read_or_stored_while_locked_idle_paused_or_out_of_hours`, `only_inside_the_work_hours_unless_the_owner_started_it_by_hand` |
| P4 | An excluded application or title pattern is stored as kind `excluded` with no application and no title. | `scope.rs` | `an_excluded_application_is_never_stored_by_title` |
| P5 | With work folders set, an activity outside them (and not on the include list) is stored as `outside` with no application, no title, no detail. | `scope.rs` | `outside_a_work_folder_no_title_is_stored` |
| P6 | A stored title is passed through the daemon's redaction, then cut to `titleMax` characters. | `scope.rs` | `a_title_is_redacted_then_cut` |
| P7 | Browser tab URLs are NOT read (the plan's decision to record them needs the browser extension: not in this item). The `url` column exists and stays empty. | `store.rs` | `the_url_column_stays_empty` |
| P8 | "Forget the last N minutes" deletes exactly the activities in that window (those that started inside it; one that began before it is cut to the window's start). | `store.rs` | `forget_removes_exactly_the_last_minutes` |
| P9 | Raw activities older than `keepDays` (default 90, 0 keeps) are deleted daily, and at the start. | `store.rs`, `run.rs` | `retention_deletes_old_rows` |
| P10 | "Delete everything" empties the store and needs `confirm`. | `mod.rs` (the routes are one call each) | `delete_everything_needs_a_confirmation_and_one_activity_goes_alone` |
| P11 | No route and no tool returns a raw window title unless asked for the list: the status, the totals and the `time` tool carry none. | `http.rs`, `tool.rs` | `no_title_in_status_totals_or_the_tool` |
| P12 | The database is on the token guard's list: the agent's file and shell tools cannot read `tracker.sqlite`. | `agent/hooks/protect.rs` | `the_tracker_database_is_a_credential_file` |
| P13 | The `time` tool asks first when the Brain is a cloud model; the card names the provider. | `tool.rs` | `the_time_tool_asks_before_a_cloud_brain_sees_totals` |
| P14 | A visible sign while it records: the title bar chip and the tray tooltip "tracking time", with Pause. | `web/src/components/TrackerChip.tsx`, `tray.rs` | `scripts/test-tracker-web.py`, `the_tray_says_tracking_time` |
| P15 | Nothing leaves the machine: the tracker has no network code, and no cloud model sees an activity. | by construction | `no_network_in_the_tracker` (greps the module) |

## 2. What it records (K1)

The sampler runs only while `tracker.enabled`, every `sampleSec` seconds (default 5), with its commands run through `nice -n 19`.
Order of a tick, each step ends the tick when it says so:

1. Not enabled, paused, or outside the work hours without a hand start: close the running activity, read nothing.
2. Read the lock (`loginctl LockedHint`, the same call as the screen watch) and the idle time. Locked, idle for `idleMin` minutes (default 5),
   or a gap since the last tick of more than `3 x sampleSec` and at least 20 seconds (a suspend): close the running activity at the last time the owner was
   seen (idle: at the moment the idle began), read no window.
3. Read the focused window (class, title, pid). Cannot be read: `unavailable`, nothing recorded, retried every minute.
4. Context, without reading other programs' files (section 3), then the scope rules (section 4), then one activity is extended or
   started.

An **activity** is `{id, start, end, kind, app, title, project, folder, branch, url}`; times are unix seconds. Consecutive samples with
the same kind, app, title, folder and branch are one activity: `end` is moved on every sample, so a crash loses at most one interval. A
switch closes the old one at the time of the sample that saw the new one, so activities touch without a gap or an overlap. `kind` is
`work`, `outside` or `excluded`.

### Which sessions work

| Session | Window | Idle |
|---|---|---|
| X11, any desktop (KDE, GNOME, other) | `xprop` on `_NET_ACTIVE_WINDOW` | `xprintidle` |
| GNOME on Wayland | the Window Calls extension (`gdbus`) | `org.gnome.Mutter.IdleMonitor` (`gdbus`) |
| KDE on Wayland, other Wayland desktops | not available: the page says "not available on this session" and nothing is recorded | not read |

A missing tool (`xprop`, `xprintidle`, the extension) is named with the install command of the package manager (`platform::install_cmd`).
Never a guess: without an idle time the sampler does not run (it would count a night as work). The KDE Wayland backend (a KWin script on
focus change) is a later item.

## 3. Context (terminal and IDE)

- **Terminal** (class in a list: konsole, kitty, alacritty, xterm, wezterm, foot, tilix, terminator, gnome-terminal, xfce4-terminal,
  ghostty, yakuake, urxvt, st): the foreground process of the window's pid, found in `/proc` (the descendants whose process group is
  the foreground group of their terminal), its `cwd`, and the git branch from the `HEAD` file of the repository that holds the folder.
  Only the owner's own processes are readable, and nothing else is read. When more than one foreground group is a candidate (one server
  process for all windows, as gnome-terminal does) there is no context: never a guess.
- **IDE** (JetBrains `jetbrains-*`, VS Code and VSCodium and Cursor, Zed, Sublime): the project name from the title by a pure parser with
  samples for each. The folder is found by looking for a directory of that name two levels under the work folders; none is found: no folder.
- Everything else has no project: a browser, a chat client.

## 4. Scope (K1)

- **Work hours**: `workDays` (1 Monday to 7 Sunday, default 1 to 5), `workStart` 08:00, `workEnd` 16:30, local time. "Record now" (a hand
  start) records until midnight, also outside the hours.
- **Work folders** (`workFolders`) and **include list** (`includeApps`): when either is set, an activity is `work` only if its folder is
  under a work folder or its application is on the include list; any other is `outside`. With neither set, everything inside the work hours
  is `work`.
- **Exclusions** (`excludeApps`, `excludeTitles`, matched without case, as a substring of the class or the title) win over everything.
  Shipped defaults: password managers (keepassxc, keepass, bitwarden, 1password, lastpass, enpass, dashlane, proton pass, seahorse),
  private browser windows ("private browsing", "incognito", "inprivate", "(private)"), and banking and health words (banking, e-banka,
  paypal, iban, health, zdravj, medical, patient, pharmacy, lekarna). The owner edits the lists.
- **Pause**: for a set time (15, 30, 60 minutes) or until resumed; a pause survives a restart (it is kept in the store). One click on the chip.
- **Forget the last N minutes** (5 to 240) and **Delete everything** (after a confirmation).

## 5. Blocks and tickets (K2)

A **block** is a run of activities of one project with no gap longer than `blockGapMin` (default 10 minutes). A run of other work shorter
than `minBlockMin` (default 2) is not a block: it is absorbed when the same project is on both sides, otherwise left out. `outside` and
`excluded` time make blocks of their own kind with no project. Blocks are computed, not stored (`blocks.rs`, a pure function).

A block is attributed to a **ticket** by the first rule that applies:

1. a ticket key in the git branch name of its activities (`feature/CYB-1234-x`; case is ignored in a branch);
2. a ticket key in a window title (`KA-31` in a title; keys of known non-keys such as UTF-8 and SHA-256 are refused);
3. the project's most recent in-progress ticket of KAgent's own ticket store (`tickets.md`), found by the project's folder;
4. else unattributed.

An owner's decision (section 6) overrides the rules for the block's project and evidence from the time he decided. The key is any
`[A-Z][A-Z0-9]{1,9}-<number>`; it need not exist in KAgent's store (Jira comes with K4).

The **current ticket** is what the owner last confirmed (the switch question, the chip's menu, or `PUT /api/tracker/current`); it is
kept in the store, shown on the chip, and cleared by the owner. A ticket's totals for today are shown on its detail pane.

## 6. The switching question (K2)

The evidence of the latest work activity (the same three rules) points at a ticket other than the current one (or there is none yet)
for longer than `switch.afterMin` (default 5): KAgent asks once, "You seem to be on KA-31 now. Switch the timer?", as a notice with the
buttons Switch, Stay, Not work (a desktop notification says the same, without buttons). Rules:

- Not more often than `switch.everyMin` (default 15), and never while a question is open (it stays open 10 minutes; no answer is no
  change and the evidence waits for the next interval).
- Never while a call is detected. A call is detected from the focused window (a call application with a call title); the platform layer
  cannot tell more, and it cannot tell whether the screen is shared, so `switch.notificationOnly` is on by default: the question is a
  notice and a desktop notification only, never spoken. Spoken (`switch.spoken`) is an opt-in, still never in a call.
- Switch: current ticket := the evidence ticket, and it applies to the block. Stay: the evidence is ignored for that project until the
  evidence changes (the time stays on the current ticket, or unattributed when there is none). Not work: the time is marked not work.
  Each answer is stored as a decision `{at, project, evidence, ticket}`; `ticket` empty means not work, `-` means unattributed.

## 7. Breaks (K2)

Only while the tracker is on, not paused, and inside the work hours. Each rule is on or off, with its minutes:

| Rule | When | Words |
|---|---|---|
| stretch | `breaks.stretchMin` (50) of continuous activity; a break of 5 minutes (idle or locked) resets it | "You have been at it for 50 minutes. Time to stretch." |
| lunch | from `breaks.lunchFrom` (12:00) when no break of 20 minutes has happened since 11:00 | "It is past 12:00 and you have not had a break. Lunch?" |
| eyes | every `breaks.eyesMin` (20) of screen time | a quiet info toast and, for two minutes, a hint in the tray tooltip; never spoken |
| end of day | at `workEnd`: "That is 7 h 40 min of work today."; once more when activity goes on 30 minutes past it | |

Delivery: a notice with Done, Snooze 10 min, Not now, and a desktop notification; spoken (`breaks.spoken`, opt-in) through a live voice
session as a `[SAY]` turn when one is open, else through the text-to-speech provider (`voice.ttsProvider`) played by `paplay` or `aplay`;
neither exists: a notification only. In a call (section 6) never spoken, and the notice is quiet. A rule fires at most once per 30
minutes (eyes spaces itself by its own interval) and Snooze says it again after 10; three snoozes in a row turn it off for the day. Eyes is never spoken.

## 8. Reading it back

- `GET /api/tracker/today` lists the day's blocks with their activities (the owner's own screen shows titles). An activity can be
  deleted, nothing else is editable in this item.
- The `time` tool (read-only): `{action: "today" | "day" | "week", date?}` returns totals per project and per ticket and the total of
  work and outside time; never a title. The list of raw activities is not a tool action (a later item may add `list` behind an extra
  card). It asks first when the Brain is a cloud model, naming the provider.
- Not built: export (the plan's third open question; one employer for now: the activity has a `client` column, always empty, so several clients can come later).

## 9. UI

- **Chip** in the title bar (next to the screen watch chip): a clock icon, "tracking" and the current ticket; a popover with the
  state, the current ticket, Pause 15 / 30 / 60 minutes or until resumed, Resume, Forget the last 15 minutes, and the open question when
  there is one. It shows whenever the daemon says the tracker records or is paused; nothing in the page can hide it.
- **Settings -> Time tracker**: the switch (the only place it can be turned on), work days and hours, work folders, the include list,
  exclusions, retention, the switching and break rules, a card "What is recorded and where" (first run), the session support line, and
  Delete everything.
- **Today** (same page, under the switches): blocks with their durations, the ticket and why ("branch", "title", "in progress"), a
  block opens to its activities, each with a Delete button.
- The ticket detail pane shows "Time today: 1 h 05 min".

## 10. Tests

Rust: the platform parsers on real samples (xprop active window and properties, xprintidle, Mutter idle, Window Calls); the context
parsers (IDE titles per IDE, `/proc` walk in a temporary tree, git `HEAD`); the engine on a fake source with a fake clock (a scripted
day: work, idle, lock, suspend, pause, hours, exclusions, folders); the store; the blocks and attribution; the switching asker; each
break rule with a fake clock (snooze, in a call, three snoozes); the privacy table above; the routes; the tool. Web:
`scripts/test-tracker-web.py` (dark and light): the page, the switch, the chip, pause, forget, today, the question toast with three
buttons.
