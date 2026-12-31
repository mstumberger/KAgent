# Spec: the footprint (v0.0.3, stages R1 to R3 and R5 of the footprint plan)

Source: the measurement of 2026-11-27 (a release daemon, 3.6 hours up: 42 MB and 8 s of CPU for the daemon, but 92 s of CPU in the
programs it starts, and 5 GB of page cache charged to its unit by one scan). Goal: KAgent is something the owner never notices
running: near zero CPU when idle, a small and bounded memory, no burst at login. R6 (voice audio in the daemon) is not in this spec: `TODO.md`. R5 (growth limits, model keep-alive, battery) is
section 7, R4 (the window) section 8.

Code: `kagent_core::footprint` (`crates/kagent-core/src/footprint/`: the spawn counter, `/proc` readers, the budgets),
`kagent_core::idle`, `kagentd/src/footprint_api.rs`, `kagentd/src/sentinel/scan_gate.rs`, `kagentd/src/startup_order.rs`,
`kagentd/src/startup_unit.rs` (the unit), `kagentd/src/disk_api.rs`, the test `crates/kagentd/tests/footprint.rs`.

## 1. Budgets (what "optimised" means)

| Budget | Release | Debug build (allowance) |
|---|---|---|
| Idle CPU of the daemon and of the programs it starts, averaged over the window | under 0.5 % of one core | 1.5 % (no optimisation: three times) |
| Daemon RSS | under 80 MB | 160 MB (twice) |
| Programs started, all together | at most 1 per minute | 1 per minute (the same: the count does not depend on the build) |
| App window (a browser in a scope of its own), idle, widget shown | under 300 MB, under 2 % of a core | the same |
| The daemon's unit, after an hour, page cache included | under 300 MB | the same |
| Login | no more than 2 s of CPU in the first minute; nothing heavier than a status read before the desktop has been up for 2 minutes | the same |

The first three are checked by a test (section 3). The window rows are read when a window exists (R4 acts on them). The unit's
memory and the login row are read by `doctor --self` on the owner's machine; no test starts a session for them.

## 2. Measuring

- **Child programs.** `footprint::note_spawn(program)` is called at every place that starts a program (`std_command` and
  `tokio_command` are `Command::new` with the count; `note_argv` names the program behind `nice`, `ionice`, `env`, `timeout`).
  The counter keeps the last hour (name, time) and the totals since the start of the daemon. Per program: last minute, last hour,
  total.
- **The daemon's own cost.** `footprint::procfs`: from `/proc/<pid>/{stat,status,fd}` the CPU time of the process (user and system), the
  CPU time of the children it waited for (`cutime`, `cstime`: the helpers), RSS, threads, open files, uptime; from the cgroup files
  (`memory.current`, `cpu.stat`, `cgroup.procs`) the same for the app window's scope (the pid of the window's browser, read through
  its `/proc/<pid>/cgroup`). Pure parsers with recorded lines; ticks are 100 per second (no libc dependency for `sysconf`).
- **Budgets.** `footprint::budget`: `Budgets::{RELEASE, DEBUG}`, `Window` (two readings and the helpers started between them),
  `evaluate` gives the rows `{name, value, limit, unit, ok}`. The helpers' CPU time counts against the daemon.
- **Where it is read.** `GET /api/footprint` (`api.md`) and `kagentd doctor --self` (asks the running daemon, prints the numbers and
  the budgets, exit 1 when one is over, 2 when no daemon answers).
- **Port.** The daemon listens on 7878. Under `KAGENT_HOME`, `KAGENT_PORT` (1024 and up) names another port (the test's spare one);
  without `KAGENT_HOME` the variable is ignored, so a stray variable cannot move the owner's daemon.

## 3. The budget test

`crates/kagentd/tests/footprint.rs`, gated by `KAGENT_FOOTPRINT=1` (a minute of idling is too long for the default run):

    KAGENT_FOOTPRINT=1 cargo test -p kagentd --test footprint -- --nocapture

It starts the debug `kagentd serve` with a temporary `KAGENT_HOME`, a spare port, `KAGENT_NO_TRAY` and `KAGENT_NO_NOTIFY`, waits for
the API, lets the start settle for 5 s, reads the process, idles 60 s, reads again, and asserts the first three budgets (debug
allowances). It runs `doctor --self` against the same daemon. It prints the numbers. The daemon is killed and the folder removed
whatever the result. Not gated: the unit tests of every part below.

## 4. What changed

### R2: scans, limits, start order

- **The setuid scan** (`sentinel/scan_gate.rs`). It was `find /usr /opt /home` hourly (page cache, 5 GB). It is now two areas with
  their own inputs: `/usr` and `/opt` are walked only after a package operation or a boot (the stamp is the modification time of the
  package database: `/var/lib/dpkg/status`, `/var/lib/rpm`, `/var/lib/pacman/local`, plus `/proc/sys/kernel/random/boot_id`), and
  never twice within an hour; `/home` is walked once a day (a root-owned setuid file cannot appear there without root). The state
  (`<data>/sentinel/scan-state.json`: boot id, package stamp, time of each walk) survives a restart, so a restart does not scan.
  `ScanGate::decide(state, inputs, now, has_baseline)` is pure and tested with a fake clock and fake stamps. A walk runs as
  `nice -n 19 ionice -c 3 find ... -xdev` (no `libc` dependency for an in-process walker with an IO class). The items of the area that
  was not walked are carried over from the baseline, so the diff reports only what the walk saw. No watcher walks a tree larger
  than 10 000 entries on a timer, except this one, by this rule.
- **Start order** (`startup_order.rs`, a list the code reads and a test asserts). What the first answer needs starts first: the API,
  the tray and the settings (0 s). The journal stream and the honeytokens (inotify) follow at once (one process, no polling). The
  periodic watcher starts at 45 s (its first GPU read 60 s later and its first `df` 150 s later), the persistence watch at 90 s, the first scan not before 5 minutes after the start. The bots,
  the calendar, the screen watch and the tracker start as before (they are lazy: each does nothing until configured).
- **The unit's limits.** The unit the daemon writes (`startup.rs`) gets `MemoryHigh=1G`, `MemoryMax=4G`, `CPUWeight=80` and
  `TasksMax=4096`. Decision of 2026-11-27: the limits must not throttle the workers the daemon starts. Coding agents already run in
  a scope of their own (`systemd-run --scope`), and so does the window; the limits sit above what a measured run of the daemon needs
  (R1: 40 to 80 MB) by a wide margin so a build the agent starts through `exec` is not the casualty. A new install gets them. An
  unit that is already installed is NOT rewritten at the start any more (the start used to rewrite it whenever the binary moved:
  now only the `ExecStart` and `WorkingDirectory` lines follow the binary, limits as they are). `GET /api/footprint/unit` says
  whether the installed unit has the limits and lists the lines that would be added; `POST /api/footprint/unit` (the owner's click,
  "Update the unit" in System, Overview) writes them, runs `daemon-reload`, and says that the limits apply at the next start of the
  daemon. Never from a `KAGENT_HOME` instance.

### R3: fewer helper programs

Ranked by the counter (a debug daemon, 65 s: `xprop` 20, `systemctl` 4, `nvidia-smi` 3, `sensors` 3, then once each: `crontab`,
`df`, `journalctl`, `lspci`, `uname`, `find`).

| Was | Now | Why not fewer |
|---|---|---|
| `xprop -root` + `xprop -id` for each sample of the time tracker, and one `xprop` per window to find the app window's id (20 programs at the start of every daemon on a desktop with 19 windows, again whenever the id was unknown) | `x11rb` in the daemon, one connection kept (`tracker/x11.rs`): the same four properties and the same class test; the property reader is tested against the `xprop` samples | the GNOME Wayland reader still calls `gdbus` (one call per sample; no D-Bus crate in `kagent-core`) |
| `sensors -j` every 30 s | `/sys/class/hwmon/hwmon*/temp*_{input,label,max,crit}` (`watch/hwmon.rs`), same labels and limits as `sensors` shows | none |
| `nvidia-smi` every 30 s | still `nvidia-smi` (no file has the temperature), but every 2 minutes (2 readings in a row at 85 C or more, a heat of 2 to 4 minutes; it was 4 readings in 2 minutes) and not while the card is asleep (`/sys/bus/pci/devices/<id>/power/runtime_status` is not `active`: asking would wake it) | the only source |
| `systemctl --failed` twice per minute | one `zbus` connection per bus kept, `ListUnitsFiltered(["failed"])` in the process (the system bus and the session bus's user manager), same names; `systemctl` only when the bus does not answer | polled once a minute, not subscribed: `PropertiesChanged` of every unit would wake the daemon more often than one call of a few hundred bytes |
| `uname -r`, `lspci` at the start | `/proc/sys/kernel/osrelease`, `/sys/bus/pci/devices/*/{vendor,class}` | none |
| `df -P --output=...` every 5 minutes | `df -B1 --output=...`: the old command was refused by `df` (`-P` and `--output` are exclusive), so **the disk-space alert never fired**; fixed, with a real sample | no `statvfs` without a libc dependency; one program every 5 minutes (20 when idle) |
| `crontab -l` every 10 minutes | kept | the user's crontab is read only through `crontab` (the spool is root-only) |
| `journalctl -f -o json` | kept: one long-lived process for the whole run | the one reader of the journal |

Each replaced parser keeps its real-output samples as tests and gets one of the new source; where both exist the test feeds the
same machine state to both and compares what the watcher would see (`temperatures` of `sensors -j` against the hwmon reader on the
same values; `parse_xprop_props` against the property reader; `failed_units` of `systemctl --output=json` against the D-Bus rows).

**The idle flag** (`kagent_core::idle`). Idle means: nothing for 2 minutes. `idle::activity()` is called by every event of the agent's stream (a turn,
a voice session) and by every request to the API except `/api/footprint` (an open window sends requests, so an open window is not idle). Pollers ask `idle::stretch(base)`: x4 while idle, capped at 10 minutes, back to the base the moment `activity()` is
called. It stretches the periodic watcher (temperatures, failed units, disk) and the GPU read. It never stretches the security
watchers (journal, honeytokens, the persistence diff) or the time tracker (its samples are the record). Not built: "the screen is
locked" as an input (it needs `loginctl` or D-Bus; the idle rule covers it after 2 minutes). The battery stretch is R5 (section 7.3).

## 5. Numbers

Measured with the test of section 3 on the owner's machine (a debug build, idle, a temporary home, the window 5 s to 65 s after
the start).

| | Before | After | Budget (debug) |
|---|---|---|---|
| CPU, daemon and helpers | 0.22 % (0.16 s of its own and 0.12 s of its helpers) | 0.23 % (0.20 s of its own, none of helpers) | 1.5 % |
| RSS | 61.3 MB | 65.6 MB | 160 MB |
| Programs started per minute (window 5 s to 65 s) | 6 | 0 | 1 |
| Programs started in the first 65 s | 36 (`xprop` 20, `systemctl` 4, `nvidia-smi` 3, `sensors` 3, `crontab`, `df`, `journalctl`, `lspci`, `uname`, `find` once) | 1 (`journalctl`, the one long-lived reader) | |

Reading the table: the daemon was already light in a minute of idling (the plan's 92 s of helper CPU in 3.6 hours is the sum of many small starts); what
changed is the number of programs, from 36 to 1 in the first minute and from about 6 to about 0 per minute afterwards, so the helpers' CPU, their forks of a
60 MB process and the page cache of the scan are gone. The 4 MB more RSS is the two kept connections and the unit-status code (the run to run spread of the
test is about 3 MB). The first scan of `/usr /opt /home` (a full core for seconds, 5 GB of cache) is not in either window: it is after 5 minutes now, and only
after a package change or a boot or once a day; in the "before" window it was running (`nice`, counted as `find`) and its CPU is not in the table because
a child that has not ended is not in `cutime`. The `KAGENT_FOOTPRINT=1` test prints the same numbers; the numbers of the unit (`MemoryCurrent` after an hour) and of
the window were not measured here (no hour, no window in a test).

## 6. Tests

`footprint`: the counter and its ageing, wrappers named by what they run, the `/proc` and cgroup parsers on recorded lines and on a
fake tree, the budgets (helpers' CPU counts, the debug allowance, the window row), the report and `doctor --self` text.
`scan_gate`: after a package change, after a boot, never twice within the interval, `/home` daily, a restart does not scan, no
baseline scans at once (after the start delay), carried-over items. `startup_order`: the list, its order, the delays. The unit:
the text with limits, the lines that an old unit lacks, an old unit is not rewritten, only `ExecStart` follows the binary, never
under `KAGENT_HOME`, the update writes into a temporary folder. `idle`: stretch, cap, snap back. The helpers: samples and
comparisons of section 4. `KAGENT_FOOTPRINT=1`: the budget test.

## 7. R5: growth limits, model keep-alive, battery

Source: `plans/resources.md` sections 3.4, 3.5 and 3.7 and the owner's decision 4 (days are settings, 0 = never). Three parts that share one rule:
**KAgent never trims what the owner made.** Conversations, memories, tickets, artifacts, the change journal, the tracker's and the usage
module's records and the audit log are never removed by anything in this section. Only caches, derived data, working files and the
rotated logs go, and only inside KAgent's own data folder.

Code: `kagent_core::footprint::growth` (the sweep, pure over a folder and a clock), `kagent_core::power` (the shared power state, beside
`idle`), `kagent_core::platform::power` (reading it), `kagent_core::audit` (rotation), `kagent-providers/src/keepalive.rs` (the hook),
`kagentd/src/footprint_growth.rs` (the settings section, the loop, the routes), `kagentd/src/local_models/keeper.rs` (keep-alive and unload),
`kagentd/src/power_loop.rs`.

### 7.1 Settings (`settings.footprint`, config.md; every key is a PROTECTED key of the `settings` tool)

| Key | Default | Range | Read by |
|---|---|---|---|
| `sweepHours` | 24 | 1 to 168 | the sweep loop: the time between two sweeps (the first one 10 minutes after the start) |
| `screenshotDays` | 7 | 0 to 3650 (0 = never) | the sweep: `screenshots/` |
| `imageDays` | 90 | 0 to 3650 (0 = never) | the sweep: images of sessions |
| `taskOutDays` | 14 | 0 to 3650 (0 = never) | the sweep: `task-out/` |
| `logsMaxMb` | 50 | 5 to 2000 | the sweep: `logs/` |
| `cacheMaxMb` | 200 | 10 to 5000 | the sweep: the caches of the window's browser profiles |
| `promptCacheMaxMb` | 4096 | 256 to 100000 | the sweep: `prompt-cache/`, the llama.cpp router's disk prompt cache (`local-models.md` section 13.4) |
| `auditRotateMb` | 50 | 1 to 1000 | the audit log: size at which the file is sealed |
| `keepAliveMinutes` | 10 | 0 to 240 | the keep-alive of a conversation's requests to a local model (7.4) |
| `unloadIdle` | true | | the explicit unload after idle (7.4) |
| `batterySaver` | true | | the power state: off means "never on battery" for every consumer (7.3) |

Why protected: a cap at 0 or a day count of 1 would wipe a cache of the agent's choosing (or, for `auditRotateMb`, make the audit log
churn files), a long `keepAliveMinutes` holds the card, and `batterySaver: false` is how the agent would keep a screen watch at full rate
on a laptop. The owner changes them on the screen or in the file; the agent reads them (the `settings` tool lists them) and cannot set
them. No tool and no route of `/api/agent/*` or MCP can sweep, unload or change the power state: the sweep and the unload are the
daemon's own timers and the owner's two buttons (7.6).

### 7.2 Growth: every store has a cap

One sweep (`growth::sweep(root, caps, now) -> Report`) runs every `sweepHours` (and for the owner's click, 7.6). It is pure over a
folder and an injected clock; it reads sizes with one `read_dir` walk per store (at most 100 000 entries and depth 8 each), at idle
priority of the daemon's own blocking pool, never in a request. It is postponed on battery (7.3), at most 3 days.

| Store (under `<data>/`) | Cap | What is trimmed, first | NEVER trimmed |
|---|---|---|---|
| `logs/` (daily log, `debug-*.log`) | `logsMaxMb` in all; the appender keeps 7 daily files already | oldest file first, until the total fits; never a file written in the last 24 hours | the newest file of each name |
| `screenshots/` | `screenshotDays` and 500 MB in all | files older than the days (0 = no age limit), then oldest first above 500 MB | files written in the last hour (a tool may be reading it) |
| `task-out/` (output of background shell tasks) | `taskOutDays` and 100 MB in all | files older than the days, then oldest first above the size | files written in the last hour (a task may still write) |
| `sessions/<id>.images/` | `imageDays` | the image file (`.png`, `.jpg`, `.webp`) of 64 KB or more whose own age passes the days; its `.json` stays so a message says "image removed", the conversation text stays | the session, its text, `<id>.jsonl`, `<id>.meta.json`, `<id>.artifacts/` (files a model made or the owner added) |
| `app-profile/`, `widget-profile/`, `reader-profile/` (the window's and the reader's browser) | `cacheMaxMb` per profile | the profile's cache folders (`Cache`, `Code Cache`, `GPUCache`, `GrShaderCache`, `ShaderCache`, `DawnCache`, `Service Worker/CacheStorage`, in the profile and in `Default/`) when their total is over the cap: all of them (a cache is rebuilt); skipped while the profile is in use (`SingletonLock` exists) | cookies, local storage, `Preferences`, everything that is not a cache folder; `browser-profile/` (the agent's browser, with the owner's logins) is not swept at all |
| `prompt-cache/` (the llama.cpp router's `--cache-disk`, plain prompt tokens of the local models) | `promptCacheMaxMb` | the oldest file first until the total fits (a prompt is read again from the start next time) | a file written in the last hour (the router may be writing or reading it) |
| `window-profile/` (the Tauri host's WebKit data, `shell.md` section 10.11) | none | nothing: WebKit's folder names are not known with certainty, so no sweep enters it (not even for `.tmp` files); the daemon makes it with mode 0700 | everything |
| `*.tmp` (the leftovers of an atomic write) in `<data>/` and one folder below | 24 hours | files whose name ends in `.tmp` and older than 24 hours | anything else; `models/`, `prompt-cache/`, the profiles and `worktrees/` are not entered |
| `*.sqlite-wal` (`net`, `markets`, `tracker`, `usage`) | 16 MB each | a checkpoint with truncate (`PRAGMA wal_checkpoint(TRUNCATE)`): the log folds into the database, no row is removed | the databases themselves |
| `net.sqlite` | rows: 14 days (the module's own hourly prune, `config.md` section 5) | the module | |
| `markets.sqlite` | rows: the module's own prune (`markets.md`) | the module | the owner's watchlist and rules |
| `tracker.sqlite` | `tracker.keepDays` (default 90, 0 keeps; the module prunes daily) | the module | the owner's record: the sweep never opens it except to checkpoint |
| `usage.sqlite` | 13 months (the module prunes at start and daily) | the module | |
| `audit.jsonl` | `auditRotateMb`: the file is **sealed** to `audit.<UTC time>.jsonl` and a new one starts whose first record chains to the last hash of the sealed one | nothing is deleted: a sealed file is the audit log and has no retention rule in the specs, so it is kept | all of it; `verify` reads the sealed files and the live one as one chain |
| `changes/` | none by the sweep | the weekly check's cleanup rows (`health.md` section 7) offer entries older than 180 days to the owner, who confirms | the journal |
| `alerts.json`, `sentinel/`, `tickets/`, `memory*`, `models/`, `calendar-state.json`, `tasks.json`, `window.json`, `last-kernel`, `heartbeat` | none | | all of it |
| `scorecard.jsonl` (the scorecard of finished runs, `workflows.md` section 18) | 20 000 rows, kept by the store itself (it drops the oldest and counts them); the sweep never opens it | | all of it: it is the owner's record, emptied only by his Reset |
| crash dumps of its own | none are written (no panic hook writes a file); the system's dumps are `health.md`'s | | |
| KAgent's temp files in `/tmp` | the weekly check removes them (`health.md` section 9.3, `own_temp`) | | |

Rules of the sweep:
- **Only inside the data folder.** The root is canonicalised once; every path it removes is built from a directory it listed itself, is
  checked with `symlink_metadata` (a symbolic link is never followed, never removed through, never counted), and its canonical parent
  must start with the canonical root. A store folder that is itself a symbolic link is skipped and reported. Nothing is removed by a
  glob or by a name taken from a file's content.
- **Deterministic.** The age is `now - mtime` with `now` injected; ties by name. The same folder and clock give the same report.
- **Only files.** Folders are not removed (except empty `<id>.images/` folders left by the image trim are kept: they cost nothing).
- **Report.** `Report {at, trimmed: [{store, files, bytes}], skipped: [{store, why}], errors: [{store, message}], stores: [{id, path, bytes, cap, over}]}`.
  It is kept in memory and in `<data>/footprint-sweep.json` (the last one), logged at info, and shown on System (7.6). A failed removal
  is an error line, never a stop: the other stores go on.
- **When.** It runs when the daemon is idle (`idle::idle_now()`), or after 6 hours of waiting for that, whichever comes
  first; it is not a reason to wake an idle laptop on battery (7.3).

Budget: one sweep reads metadata only. The footprint test (section 3) asserts that the sweep loop adds no process and that a sweep of
the test's data folder (a few hundred files) takes under 200 ms; the loop wakes once per `sweepHours`, which is inside "nothing wakes
more often than every 5 s".

### 7.3 Power state and battery

`kagent_core::power` is the one shared state, beside `idle`. `power::Snapshot {on_battery, source, since, enabled}`; a poller in the
daemon (`power_loop.rs`) reads `platform::power::read()` every 60 seconds (3 minutes while idle) and calls `power::set(reading, now)`.
Consumers never read `/sys` themselves: they ask `power::snapshot()` (or `power::pace(consumer, base)` / `power::allow(consumer)`, which
call it and note which consumer asked, for the System page).

- **Reading** (`platform::power`, through a root path so tests use a temporary tree; no process, no new dependency): in
  `/sys/class/power_supply/*`, a supply of `type` `Battery` whose `scope` is not `Device` (a mouse or headset battery is not the
  machine's) is the battery; `status` is `Discharging`; and no supply of type `Mains` or `USB*` has `online` 1. That is "on battery". A
  desktop with no battery, an unreadable folder, a `Full`, `Charging`, `Not charging` or `Unknown` status are all "not on battery"
  (the safe side: nothing is slowed on a doubt). `KAGENT_FAKE_POWER` (`battery` or `mains`, honoured in a debug build only, through
  `seams.rs`) stands in for the machine in the daemon's tests; a test of a consumer uses `power::fake(on_battery)` for its own thread.
- **The stretch** is the idle rule's: x4, capped at 10 minutes, never below the base (`power::stretch`). `power::pace(c, base)` is
  `max(idle::stretch(base), battery stretch)`.
- `batterySaver` false makes `snapshot().on_battery` false for every consumer (the reading is still shown).

| Consumer (`power::Consumer`) | Where | On battery | On mains |
|---|---|---|---|
| `periodic` (temperatures, failed units, disk, the GPU read) | `watch/sources.rs` | interval x4, at most 10 minutes | the base (30 s), stretched by idle as before |
| `quota` (the providers' quota poller) | `usage/quota.rs` | interval x4, at most 10 minutes | 60 s |
| `markets` (feeds and prices) | `markets/run.rs` | pass interval x4, at most 10 minutes (30 s becomes 2 minutes) | 30 s |
| `screen_watch` (looks at the screen) | `screen_watch/run.rs` | the wait between looks x2, at most 60 s; the note says "on battery: every N s" | `everySec` |
| `scan` (the setuid walks of `/usr /opt` and `/home`) | `sentinel/persistence.rs` | postponed until mains; the first baseline is not (a baseline must exist) | `scan_gate` as before |
| `server_signs` (the reads of a server's logs for attack signs, `security-checks.md` section 19) | `seccheck/signs_run.rs` | interval x4, at most 10 minutes | 5 minutes, stretched by idle |
| `weekly_check` (the weekly health check) | `tasks/store/claim.rs` | not started; its slot moves 30 minutes on, again and again until mains; "Run now" of the owner still runs it | at its slot |
| `sweep` (7.2) | `footprint_growth.rs` | postponed until mains or 3 days overdue | every `sweepHours` |
| `local_models` (keep-alive and idle stop) | `local_models/keeper.rs`, `local_models/router.rs` | keep-alive 30 s instead of `keepAliveMinutes`; the models of KAgent's llama.cpp router sleep after 1 minute idle instead of `models.idleMinutes` (read when the router starts) | the settings |

Never slowed, on battery or idle: the journal reader and the honeytokens, the persistence diff of the cheap parts, the time tracker (its
samples are the record), alerts and notices, the owner's own requests, the voice session, and any turn. A watch that is already running
goes on (slower), it is not stopped; a start already asks every time (`tools.md`), and on battery its card says so ("on battery: the looks are spaced further apart and still use
power") before the owner agrees; a refusal without a card is not built, the slower rate is the part that saves the power (decision, 7.8).

### 7.4 Model keep-alive

Local models here are Ollama (the provider's `api_type` `ollamaNative`, or a provider made from the `ollama` template) and the llama-server
KAgent starts (`local-models.md` section 13).

| Job | `keep_alive` sent | Why |
|---|---|---|
| a conversation turn (the Brain and its tools, voice turns) | `keepAliveMinutes` (10 minutes) | the next message comes soon |
| one-off requests: a title, an image read, a compaction, training and evaluation calls | 30 s | `ModelOptions.keep_alive`, set by the caller |
| a scheduled task that has ended | the model is unloaded at once (7.4.1) if no other request came after the run started | nobody waits for it |
| any request while on battery | 30 s | 7.3 |
| `keepAliveMinutes` 0 | `0` (Ollama unloads when the answer is done) | the owner's choice |

`keep_alive` is the native `/api/chat` field (a number of seconds as a string with a unit: `"600s"`). A provider that talks Ollama
through the OpenAI-compatible `/v1` route gets no field (the route ignores it); for it the unload below is what lets the model go.

**7.4.1 The keeper** (`local_models/keeper.rs`): `kagent_providers::KeepAlive` is a trait with one method, `request(provider_base,
model, asked) -> Option<String>`, called for every request to a local Ollama model (native or `/v1`); the keeper records `{base, model,
last_use, sent_keep_alive}` and answers the value to send. An unload loop sleeps until the earliest `last_use + sent + 15 s` of a
recorded model (no timer when none is recorded: nothing polls), then:
1. asks `GET /api/ps` of that base; a model not listed is forgotten (Ollama already let it go);
2. reads its `expires_at`. **Another program's use is told by the expiry:** a request of KAgent that sent `keep_alive` K at time T makes
   Ollama expire the model at T + K. If `expires_at` is within 15 s of KAgent's expectation, nobody asked since: KAgent unloads it. If it is
   later or earlier, some other client asked after KAgent (with its own keep-alive): the model is left alone, KAgent forgets it, and the
   sweep line says "in use by another program". A model that Ollama lists and KAgent never asked for is never touched.
   What this cannot tell: another program that asked at the same instant with the same keep-alive. The window is 15 s and the cost of
   being wrong is a reload.
3. unloads with `POST /api/generate {"model": m, "keep_alive": 0}` (Ollama's documented unload; no prompt, no generation).
Unload only runs when `unloadIdle` is true. The owner's "Unload" button of the Local models page is not changed. A scheduled task's end
calls `keeper.task_ended(started)`: the models used since `started` are unloaded now, by the same three steps.
The models of KAgent's llama.cpp router already sleep when idle (`--sleep-idle-seconds` from `models.idleMinutes`, `local_models/router.rs`,
read when the router starts); on battery the limit is 1 minute. Sleeping is not enough: a sleeping model gives back the GPU but its process keeps gigabytes of swap, so the daemon unloads a sleeping model KAgent used, on its own router and on the owner's loopback router (`resources.md` section 3a; it follows `unloadIdle`). A request to a router provider never asks the keeper and never carries
`keep_alive` (`local-models.md` section 13C.4); the one-off 30 s and the unload after a scheduled task have no router equivalent (not built).

### 7.5 Audit rotation

`AuditLog` counts the bytes of the live file (read from the file's length at open). An append that finds `auditRotateMb` reached, under
the log's own lock, renames the file to `audit.<UTC yyyymmddThhmmssZ>.jsonl` (mode and content unchanged), opens a new `audit.jsonl`, and
the next record has `prev` = the last hash as always (the chain is the in-memory `last_hash`, so nothing special is written). `verify(path)`
orders the sealed siblings (`<stem>.<time>.<ext>`, lexical order is time order), checks the first has `prev` of zeros, each next chains to
the last hash of the one before, then the live file; a missing or edited sealed file breaks the chain at the file after it. The audit view
of the API reads the live file (older records are in the sealed ones). The protect hook treats `audit.*.jsonl` as it does `audit.jsonl`.

### 7.6 API and the System page

| Route | |
|---|---|
| `GET /api/footprint/growth` | `{power: {onBattery, source, since, enabled, slowed: [{consumer, what}], reading}, stores: [{id, path, bytes, cap, over, trims, never}], sweep: {at, trimmed, skipped, errors, running} \| null, models: {keepAliveMinutes, tracked: [{model, lastUse, keepAlive}]}}`. Not counted as activity by the idle flag. |
| `POST /api/footprint/sweep` | the owner's click: one sweep now (also on battery); answers the report; 409 while one runs. Not an agent route. |

System, Overview, below "What KAgent costs": a card "Power and growth": the power state (mains, or "on battery" since a time) with the list of what is
slowed and the rate it now has; the stores with size, cap and an over mark; the last sweep with what it trimmed ("nothing" is said); a **Sweep now** button.

### 7.7 Tests

Core: the stores table and each rule (age, size, the 1 hour and 24 hour guards, the 64 KB limit of images, a store that is a symbolic
link, a symbolic link inside a store that points outside the root: the target is not touched and not counted, a `..` in a listed
name is impossible because names come from `read_dir`), the report, the sweep's determinism (two runs on copies give one report), what is never trimmed (a tree with a conversation, an artifact,
a change entry, `audit*.jsonl`, `tracker.sqlite`, `browser-profile/` and a watchlist survives a sweep with every cap at its smallest).
Power: the `/sys` reader on recorded trees (laptop on battery, on mains, full, a desktop, a peripheral battery, an unreadable folder),
the stretch, `batterySaver` off, and one test per consumer of the table above that sets a fake power state and shows the consumer's
interval or decision on battery and on mains; a test that the consumers listed in `power::CONSUMERS` and the cases of that test are the
same list. Keep-alive: a fake Ollama on loopback (`/api/chat`, `/api/ps`, `/api/generate`) with the request bodies recorded: the field in
the body of a conversation request, of a one-off, on battery; the unload after idle by an injected clock; a model another client touched
is left; a model KAgent never used is left; `unloadIdle` off; nothing unloaded while a request is in flight. Audit: rotation, the chain
across files, a tampered sealed file, a deleted one. Settings: every key is protected (the `settings` tool refuses each and leaves the
file unchanged), the ranges, each key has a consumer. Daemon: the routes, the loop's postponement on battery. Web: the card (power on
battery and on mains, the slowed list, the stores, the report, Sweep now posts once).

## 8. R4: the window (v0.0.3)

Source: `plans/resources.md` section 3.1 (the window costs 1.2 GB, 11 processes) and the owner's decision 1 of 2026-11-27: a hidden window is
closed at once, no wait, no keep-warm default. Code: `appwin/lifecycle.rs` (the loop and its pure `decide`), `appwin/closing.rs` (the
count, the close), `appwin/profile.rs`, `appwin/card_notice.rs`, `appwin/layout.rs` (`MEMORY_FLAGS`), `web/src/idle.ts`, `web/src/draft.ts`,
the router's remembered place.

### 8.1 The lifecycle

| State | How it is entered | What runs |
|---|---|---|
| open (compact or full) | the tray, a shortcut, `POST /api/ui/window`, KRunner, "Listen" with no window | the browser: the app profile, the page |
| hidden | "Hide to tray", the tray's toggle, `{mode: "hidden"}`: the daemon stores the window's place in `window.json` first (as before), minimizes it and starts the count (`AppWindows::hidden_since`) | the browser, minimized, until the delay is over |
| closed | the delay is over and no voice session lives in the page: the window manager is asked to close the window (KWin `closeWindow()`, else `wmctrl -i -c`); the browser has 5 s to end, is sent SIGTERM, then killed (3 s later). Its scope ends with it | no browser process at all |
| open again | the same entries as the first row: a new browser in the same profile, with a new ticket, in the mode and place of `window.json` | |

- **Who decides.** "Hidden" is the daemon's mode (`AppWindows::mode`), set by `set_mode_with` for every way of hiding. Nothing else hides a
  window; the page's Hide button posts `/api/ui/window`. The loop sleeps until the deadline (`hidden_since + windowCloseAfterSecs`) or until
  the daemon notifies a change of the window; it polls nothing. A window hidden for good (`windowKeepWarm`) is left alone.
- **Not while a voice session lives in the page.** With `voice.audio = page` the audio (microphone, playback, echo cancellation) is the page's, and with `voice.audio = daemon` it is the daemon's (R6, `voice-audio.md`): a daemon session does not hold the window, it is closed as for any hidden window. A
  hidden window with a voice session (`ui.voice().status` not `idle` or `error`, reported by the page) is asked again every 30 s and closed when the session ends.
- **A reopen** restores: the mode and the place of the window (`window.json`: `compact`, `full`, `mode`, as when it was hidden), the
  view and the conversation (the address; below), and the unsent composer text. The address the daemon opens has `?resume`: a page that
  opens at the bare address with `resume` goes to the path stored in the profile's `localStorage` (`kagent.place`, written by the router
  at every place), else to the chat. A link with a place (`#session=`, `#view=`) wins; a page without `resume` (a launcher, a test) opens the chat as before. The scroll
  of the chat follows its end as always; the plan names the view only, so the scroll of other pages is not stored.
- **Nothing is lost.** A running turn, a task, a download and a pending approval are the daemon's. The composer text is written to
  `localStorage` (`kagent.draft`) 300 ms after the last key and when the page is hidden or ends (`draft.ts`); it is put back when the
  composer opens and cleared by a send. The token is in the same storage as before.
- **A pending approval** (section 8.6) is never answered by the closing of a window.
- **The browser behind its launcher** (`appwin/browser_procs.rs`). The daemon's child is not always the browser: `/usr/bin/brave-browser`
  and `google-chrome` are shell scripts that start the browser as their own child and wait for it, and a Chromium of today moves itself
  into a scope of its own. A signal to the child alone ends the script and leaves the window. So the close waits for, and signals, the
  browser itself too: every process of this user with the argument `--user-data-dir=<data>/app-profile` and no `--type=` (the helpers end
  with their browser), read from `/proc` (no program is started). The owner's own browser and the reader's have another profile and are
  never matched (`main_pids`, pure, tested). What is left after the 3 s is killed.
- **Quit ends the window** (the tray's Quit, `AppWindows::close_for_quit`): shown or hidden, by the steps of the "closed" row, before the
  daemon stops itself. A window left behind has no border and no daemon behind its page, so nothing the owner could close it with
  (found 2026-12-31: Quit ended the launcher script only and the widget stayed on the desktop). A stop of the unit (`systemctl stop`,
  a restart, an update) still leaves the window for the next daemon to adopt (`scope.rs`).
- Not closed: the widget or the main window while shown (Quit apart); a window of an older daemon that this daemon adopts is closed by the same
  rule once it is hidden (the count starts at the adoption).

### 8.2 Settings (`settings.footprint`, protected keys of the `settings` tool)

| Key | Default | Range | Meaning |
|---|---|---|---|
| `windowKeepWarm` | false | | true: a hidden window's browser lives on (the behaviour before R4; the plan's `window.keepWarm`) |
| `windowCloseAfterSecs` | 0 | 0..3600 | seconds a window stays hidden before its browser is closed; 0 is the owner's decision (the plan's 3.1 said 5 minutes; decision 1 of section 6 of the plan replaced it) |
| `windowFlags` | true | | the memory flags of section 8.4 on the browser's command line; off if one breaks the microphone or the orb |
| `windowHost` | `browser` | `browser`, `tauri` | which program shows the window: the browser, or KAgent's own Tauri host `kagent-window` when it is installed (`shell.md` section 10.11; the browser when it is not) |

Consumers: `AppWindows::set_policy` (at the start and after every change of the settings) feeds `lifecycle::decide`, `command_line`
and, for `windowHost`, `AppWindows::launch` (the host is chosen at each start of the window). The lifecycle is the same for the Tauri
host: "closed" sends it `quit` and ends its process (`kagent-window`, `WebKitWebProcess`, `WebKitNetworkProcess`), and the budget
row "App window" counts those three. T0 measured them on software rendering only (`shell.md` section 10.11). For this host the page is
also needed while an approval card waits (the browser's window is closed then, as in 8.6), and the host's hide is its own `hide` (the page
lives on until the delay is over): `shell.md` section 10.13.

### 8.3 One profile

There is one profile for the main window and the widget: `<data>/app-profile` (one browser, class `kagent-app`, one window that
changes mode; the widget is not a second browser). An older installation also has `<data>/widget-profile` (147 MB and 133 MB in the
plan's measurement); no code reads it. The first start of the window (and the daemon's start) runs `profile::migrate`, once and idempotent:

- **Retired:** `widget-profile` is renamed to `widget-profile.retired` and its cache folders (`Cache`, `Code Cache`, `GPUCache`,
  `GrShaderCache`, `ShaderCache`, `DawnCache`, `Service Worker/CacheStorage`; rebuilt data) are removed. The rest (cookies, local storage,
  preferences) is **not deleted**, as the growth sweep never deletes those: the owner may remove the folder (the Disk page lists it).
- **Not merged:** nothing of it goes into `app-profile` (a Chromium store is not safe to merge; the widget's page keeps no state of its own in the profile).
- **Left alone:** `app-profile`, `browser-profile` (the agent's browser), `reader-profile` (the reader's own, as `web.md` section 8 says) and the owner's browsers, which are never read.
- **Failure:** a profile with a live `SingletonLock` (a browser has it open), an existing `widget-profile.retired` or a failed rename leave everything where it was, working; the next start tries again.
- The sweep keeps trimming `app-profile` caches and, while it exists, `widget-profile` (it never enters `widget-profile.retired`).

### 8.4 The launch flags

From the plan's list of section 3.1 ("Chromium flags for the app window") and nothing else; each is measured by the owner before and after
(`scenarios.md`); one that breaks the microphone or the orb is dropped (`windowFlags` off turns them all off at once).

| Flag | What it does |
|---|---|
| `--renderer-process-limit=1` | at most one renderer process for the window's pages |
| `--disable-extensions` | no extensions load in the window's profile |
| `--disable-background-networking` | no background requests of the browser itself (update, safe browsing, and the like) |
| `--disable-component-update` | no download of browser components |
| `--disable-features=Translate,MediaRouter` | no translate service, no casting service |
| `--disk-cache-size=20000000` | the disk cache of the profile is at most 20 MB (bytes) |

Not added: "no GPU process" (the plan names the idea for a machine without a compositor, not a flag, and a wrong guess would
break the orb). The flags that were there stay: `--app=<url>`, `--class`, `--user-data-dir`, `--no-first-run`,
`--no-default-browser-check`, `--autoplay-policy=no-user-gesture-required`, `--window-size`. The line holds no token and no ticket beyond the one-time `#ticket=`
fragment of `shell.md` section 10.4, no `--remote-debugging-*`, no `--no-sandbox`.

### 8.5 An idle page (`web/src/idle.ts`)

The plan: "stop timers and the orb animation when `document.hidden`". Idle is: the page's `visibilityState` is `hidden` (minimized, covered,
on another desktop, or the window manager says so) and no voice session is live in it (`voice.status` is not `idle` or `error`). An unfocused but visible
window is not idle (the owner is looking at it); the plan names no focus delay, so none is added.

- Every `setInterval` of the page stops (one patch, `installIdle`: it covers the 25 polls and clocks and every future one); the orb draws no frame; the
  WebSocket stays open and its events are applied (they are the daemon's, nothing is dropped, and the plan does not ask to stop the per-token events).
- On return every interval runs once and is started again, and after an idle of 5 seconds or more the store reads `/api/state`, the sessions, the watch,
  the tracker, the usage and the open conversation (`storeEvents.catchUp`), the same routes the page reads at its start. A blink under 5 s reads nothing.
- Nothing is dropped from memory: the plan's list for the page has no "drop" item (windowing of long conversations is `ui-performance.md`).

### 8.6 An approval with no window

The broker keeps a card and its turn waits whether or not a window exists (`GET /api/state` `pendingApprovals` fills the reopened page).
While the window is hidden or closed the daemon sends one desktop notification per card (`appwin/card_notice.rs`: critical urgency,
"KAgent is waiting for you", the tool's name or "a plan", never the command, the path or the summary) and does not open the window by itself. The
approval timeout (`approvalTimeoutSec`) is as before: a card nobody answers in time is denied, with or without a window; closing a window answers nothing.
Where the notification server shows buttons, the notice has "Open" and "Deny" (never "Allow": `notices.md` section 7).

### 8.7 Tests and numbers

- Rust: `decide` with an injected clock (before, at, after the delay; voice; `windowKeepWarm`; 0 s); the loop on a fake browser with a paused clock
  (closed once after the delay, not again while closed, closed again after the next hide, a show cancels it, voice keeps it, keep-warm keeps it);
  the migration in a temporary folder (retired once, idempotent, in use, a failed step, nothing else touched); the command line (the plan's flags
  exactly, no other flag, no token, one `#ticket=`, one profile for both modes, `windowFlags` off); the card notice (no command in it, critical, a
  card raised while closed waits an hour and is answered afterwards); the settings (ranges, protected).
- Web, `scripts/test-footprint-web.py`: timers stop when hidden and run again, no request of its own while hidden, the catch-up routes on return, a
  blink reads nothing, the place and the draft survive a reload.
- `KAGENT_FOOTPRINT=1`, second test: with a stand-in browser (`exec sleep`), no display, no desktop: the window is opened and hidden, and the
  browser process is gone within 20 s (processes after the hide: 0); no program is started in the next 20 s (no lookup of a window that does not exist).
- Not measured here (the owner, `scenarios.md`): the memory before and after hiding, the reopen time, that the flags leave the microphone and the orb working.
