# Spec: the footprint (v0.0.3, stages R1 to R3 of the footprint plan)

Source: the measurement of 2026-11-27 (a release daemon, 3.6 hours up: 42 MB and 8 s of CPU for the daemon, but 92 s of CPU in the
programs it starts, and 5 GB of page cache charged to its unit by one scan). Goal: KAgent is something the owner never notices
running: near zero CPU when idle, a small and bounded memory, no burst at login. R4 (the window), R5 (growth limits, keep-alive)
and R6 (voice audio in the daemon) are not in this spec: `TODO.md`.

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
locked" as an input (it needs `loginctl` or D-Bus; the idle rule covers it after 2 minutes) and the battery stretch (R5).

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
