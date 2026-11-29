# Spec: health check and cleanup (v0.0.3, stages C1 and C2)

Source: the crash triage of 2026-11-28 (an IDE's embedded browser helper aborted 285 times, each a 112 MB core
dump, and a saved desktop session restored its crash handler at every login). The feature does what that triage
did, in three steps that always come in this order: **find**, **explain**, then **act only on what is approved**.
C1 is the first two (read-only), C2 the third. C3 (a weekly task, thresholds, notices) is not built: `TODO.md`.

Code: `kagent_core::health` (`crates/kagent-core/src/health/`), the tool `tools/health.rs`, the routes
`crates/kagentd/src/health_api.rs`, the view `web/src/views/Health.tsx`.

## 1. The tool

`health {action: "scan" | "explain" | "disk" | "fix", id?, files?}`, group `system`.

| Action | Does | Assessment |
|---|---|---|
| `scan` | runs every collector, groups the findings by cause, keeps the report as the last scan | read-only |
| `explain` | one cause in full (its id), or the last scan's summary when `id` is omitted; scans first when there is none | read-only |
| `disk` | the file systems and the largest folders under the home (names and sizes), section 7 | read-only |
| `fix` | the no-root part of ONE cause (`id` required), then the re-check | mutating, destructive, `always_ask` |

- `fix` asks in every permission mode, from chat, voice, Telegram and an outside agent (`tools.md` section 0, `voice-control.md`
  section 4). It is never covered by a stored rule or a session allowance. There is no "fix all": an `id` is required, and `all`,
  `*` and an empty id are refused with `not done`.
- The approval card (`preview`) is computed from a fresh collection and lists exactly what will change: each item (path, kind, size), the
  sum freed, what is kept, and the commands that will NOT be run. The call re-checks every item again at execution (an item that
  became unsafe in between is skipped and reported, never forced).
- `files` (fix only): exact paths of dump files the owner named; the only way a dump newer than the age limit (section 6) is touched.
- Results: `ok` for scan and explain; `fix` answers `ok` when everything planned was done and confirmed, `partial` (`done`, `missing`,
  `next`) when an item was skipped or an effect is "not yet confirmed", `not_done` when nothing was changed (unknown id, nothing to do,
  all items refused).
- A collector whose program is missing is `not available here: <program> is not installed`; a collector that failed is `not available
  here: <reason>`. Neither is an error and neither reads as an empty success ("no crashes" is said only when `coredumpctl` ran).

## 2. Collectors (find)

Each is `collect_x(...)`, which runs a read-only command through `tools::exec` (prefixed `nice -n 19`, a 20 s timeout, an output
cap of 2 MB) or reads a file, and a pure `parse_x(text)` tested on recorded samples (`health/samples.rs`). The program is looked up
in `PATH` first; absent means "not available here". Package managers come from `platform::package_manager()`.

| Area | Source | Parser |
|---|---|---|
| Crashes | `coredumpctl list --json=short` (`time` in microseconds, `pid`, `uid`, `sig`, `corefile`, `exe`, `size`); exit 1 with "No coredumps found." is an empty result | `parse_coredumps` |
| Crash reports | `/var/crash/*.crash` (name, size, mtime, owner uid); apport names the program in the file name | `parse_crash_name` |
| Failed units | `systemctl --failed --no-legend --plain` and the same with `--user` | `parse_failed_units` |
| Disk: journals | `journalctl --disk-usage` | `parse_journal_usage` |
| Disk: package cache | apt `/var/cache/apt/archives`, dnf `/var/cache/libdnf5` or `/var/cache/dnf`, pacman `/var/cache/pacman/pkg` | folder walk |
| Disk: containers | `docker system df --format '{{json .}}'` or `podman system df --format json`, only when installed | `parse_docker_df`, `parse_podman_df` |
| Disk: trash, known caches | `~/.local/share/Trash`, the allow-list of section 6 | folder walk |
| Disk: largest folders | the children of the home, depth 2, a 12 s limit; a cut result says "partial: time limit" | folder walk with a deadline |
| Core dumps | the `size` and `corefile` of the `coredumpctl` rows (the dump folder is root-only, so it is not read) | `parse_coredumps` |
| Memory | RAM-backed folders (`/tmp`, `/dev/shm`, `/run/user/<uid>`, only those that `/proc/self/mounts` lists as `tmpfs` or `ramfs`: a `/tmp` on disk is not scanned, its leftovers could only go to the trash, and the trash is on another filesystem): entries by owner and name prefix, size, and whether a live process holds each (`/proc/<pid>/{cwd,exe,fd/*}` and the file paths in `/proc/<pid>/maps`); `/proc/meminfo` (`parse_meminfo`) for RAM and swap; the largest processes by RSS (`/proc/<pid>/status`) | `parse_meminfo`, `parse_status_rss`, `holds` |
| Session | `~/.config/autostart/*.desktop` (`parse_desktop`) and the KDE saved session `~/.config/session/*` (`parse_session_groups`, restart commands). GNOME's saved session is not read yet (`TODO.md`) | pure parsers |
| KAgent's own | `kagent-*` in a RAM-backed folder (test-browser profiles are in the RAM row); the change journal's old entries (older than 180 days, from the journal's own folder) | name patterns |

Collectors never run a cleaning command. `du`, `find` and `rm` are not used: sizes come from a folder walk that never follows a
symlink and never crosses into another filesystem.

## 3. Causes (explain)

Core dumps are counted inside the crash cause of their program (and `crash:other`), which carries the root commands that remove them; there is no separate card for the dump folder.

`group_causes(&Facts, &Env) -> Vec<Cause>`. A cause has: `id`, `title`, `area`, `count`, `bytes`, `confidence` (`high`, `medium`,
`low`), `summary` (one sentence), `evidence` (`{command, count, note}` rows: the commands that ran and what they counted), `items` (a
few lines of detail), and `actions` (one of each kind at most). Sorted by bytes, then count. A cause with count 0 and no bytes is
not listed. Ids are stable: they are what `fix` takes.

| Id | Cause | Confidence |
|---|---|---|
| `crash:<program>` | one program crashed 3 times or more in 30 days (count in 7 and 30 days, the size of its kept dumps, signal, first and last time, the pattern: bursts of 3 or more crashes within 3 minutes, at least 2 bursts covering 80 percent of the crashes, said as "right after login or boot"; "one parent" is not read yet) with the saved-session and autostart entries that restore it (an entry matches when its command has the crashed program's file name or lives in the same folder) | high with a pattern, else medium |
| `crash:other` | the crashes of programs that crashed once or twice: "one-offs without a pattern" | low |
| `units:system`, `units:user` | failed units, since when | high |
| `disk:crash-reports` | `/var/crash` | high |
| `disk:journal` | journals over 500 MB | high |
| `disk:pkgcache` | package cache over 500 MB | high |
| `disk:containers` | reclaimable image and build cache sizes | high |
| `disk:caches` | known caches (the allow-list) over 200 MB | high |
| `disk:trash` | the trash over 500 MB | high |
| `disk:home` | the largest folders under the home, when none of the above explains them | low |
| `ram:leftovers` | folders in a RAM-backed path that match a known leftover pattern, by owner and prefix, with whether a process holds each | high when none is held |
| `mem:pressure` | available RAM under 20 percent or swap used over 25 percent: the largest processes | medium |
| `kagent:temp` | KAgent's own temp folders (`kagent-*`) in a RAM-backed folder; test-browser profiles (`puppeteer_dev_*`, `playwright_*`, `.org.chromium.*`) are in `ram:leftovers` | high |
| `kagent:journals` | change-journal entries older than 180 days | high |

The crash group for the 2026-11-28 triage (fixture `samples::TRIAGE`): one program, 285 aborts (signal 6), each dump 112 MB (the
`size` of the JSON rows), its crash handler restored at every login by saved-session entries. `parse_coredumps` gives 285 entries and
the report says "285 crashes (signal 6 ABRT)", "at every login", the size of the dumps and the entries that restore it. The tests
assert those words.

### Action kinds

| Kind (`actions[].kind`) | Meaning |
|---|---|
| `no_root` | KAgent can do it after approval (`fix`): reversible or said to be not. Lists the items. |
| `owner_command` | commands shown as text for the owner to copy (`root: true` when they need `sudo`). KAgent never runs them. Includes the container commands (build cache, dangling images) even though they need no root. |
| `not_fixable` | the reason (a vendor's bug, a one-off without a pattern, only the owner knows what to keep). |

The commands (`health/rootcmds.rs`), per package manager where it differs:

| Need | Command shown |
|---|---|
| core dumps older than 7 days | `sudo find /var/lib/systemd/coredump -type f -mtime +7 -delete` |
| cap future dumps | `printf '[Coredump]\nMaxUse=1G\nKeepFree=2G\nExternalSizeMax=64M\n' \| sudo tee /etc/systemd/coredump.conf.d/kagent-limit.conf` |
| system failed units | `sudo systemctl reset-failed` |
| journals | `sudo journalctl --vacuum-size=500M` |
| package cache | apt `sudo apt-get clean`, dnf `sudo dnf clean packages`, pacman `sudo paccache -rk2` (or `sudo pacman -Sc`) |
| crash reports of another owner | `sudo find /var/crash -type f -mtime +7 -delete` |
| container build cache | `docker builder prune` |
| dangling images | `docker image prune` (podman: `podman image prune`; podman has no build cache command here) |
| trash | `gio trash --empty` |

Containers: only the build cache and dangling images are offered, and always as owner commands. No command mentions a volume, `-a`,
`--volumes` or `system prune` for docker; KAgent never touches a container volume.

## 4. What `fix` does (act)

Fixes without root, one cause at a time, each recorded in the change journal (`config.md` section 7) with `tool: "health"`:

| Item | How | Undo |
|---|---|---|
| a saved-session group or an edited file | the file is copied next to itself as `<name>.kagent-bak-<YYYYMMDD-HHMMSS>` and the edit is written; before and after are stored | `restore_file` (the sibling backup): Changes undoes it |
| an autostart entry that restores a crashing program | the entry is copied to the backup (as above) and removed | `restore_file` |
| a folder of KAgent's own leftovers or a known cache | moved to the trash (`~/.local/share/Trash/files` with its `.trashinfo`) | `restore_moved` (moves it back; refuses when the place is taken) |
| a leftover folder under a RAM-backed path (no live process holds it, known pattern) | removed (the trash would be another disk) | none: said on the card |
| a user crash report in `/var/crash` (owned by the owner, older than the age limit unless named) | moved to the trash; a move across filesystems is `not done` for that item | `restore_moved` |
| failed user units | `systemctl --user reset-failed <unit>` | none: it clears a display flag; the unit names are in the journal entry |

Anything else is not done: the root part is `owner_command` text only.

After a fix the collectors of that cause run again. The answer lists, per item, done or skipped (and why), the space freed (before
and after), what the re-check now shows, and "not yet confirmed" for what needs a restart (a changed saved session applies at the next
login; an autostart entry at the next login; a program that is still running keeps crashing until restarted), with the change ids.

## 5. The view

A tab of **System** ("Overview", "Health check" and, section 7, "Disk"), not a tenth sidebar entry: `sidebar.md` fixes nine entries and the shell,
sidebar and work suites count them; the Health check is part of knowing the machine, next to the Doctor card that scores it. (The
Doctor card keeps its name; the tab is "Health check".)

- Header: the last scan's time ("Last scan 10:42, took 8 s") and the button **Scan again**.
- States: never scanned (a button, no cards), scanning (progress text, the button disabled), not available (a card per area that
  could not be read with the reason, "not available here"), nothing found ("Nothing to fix").
- A card per cause: title, size, count, confidence, the summary, the evidence rows (command and count), then the actions: for
  `no_root` a **Fix...** button (it runs the tool through `POST /api/ui/tools/health/call`; the approval card appears as for any call),
  for `owner_command` the commands in a code block each with **Copy**, for `not_fixable` the reason. The result of a fix replaces
  the card's text with the re-check.
- Routes: `GET /api/health` (`{report, scanning}`; the report is `null` before the first scan of this daemon run), `POST /api/health/scan` (one scan at a time; returns `{report}`). The last report is kept in memory: a restart of the daemon forgets it. After a fix the re-checked causes replace those of the last report. `api.md` section 14.

## 6. What is never touched (each enforced in `health/guard.rs`, each with a test)

1. **No root is ever run.** The fix module has no privileged exec; its only command runner refuses `sudo`, `pkexec`, `doas`, `su` and
   `run0` as the program or as the first word after `nice`/`env`; the root commands exist only as strings (`OwnerCmd`). A test scans
   the module sources for `.privileged(` and for any other way to start a program.
2. **A folder a live process holds** (cwd, executable, an open file, a mapped file, in or below the folder) is not planned and is
   checked again at execution.
3. **Under the home only the allow-list is removed**: `~/.cache/{thumbnails,pip,yarn,go-build,mesa_shader_cache,fontconfig}`,
   `~/.npm/_cacache`, `~/.cache/kagent-*`, and nothing else. Any other path under the home is refused, including `~/.cache` itself,
   `~/.local/share`, `~/Documents` and a path with `..`.
4. **A dump newer than the age limit** (7 days; `core`, `core.*`, `*.core`, `*.crash`, `*.zst`/`*.lz4`/`*.xz` in a dump folder) is not removed unless
   its exact path is in `files` of the approved call.
5. **Container volumes** are never touched and never in a command (section 3).
6. **A symlink** is never followed: the item must not be a symlink, its resolved parent must be the expected parent, and the walk of
   a folder does not enter a symlink; a leftover that is a symlink is refused and reported.
7. A RAM-backed leftover must match a known pattern (`kagent-*`, `puppeteer_dev_*`, `playwright_*`, `.org.chromium.*`,
   `.com.google.Chrome.*`, `rust_mozprofile*`, `scoped_dir*`) AND be owned by the owner AND be held by no process. A folder of another
   owner, a socket or a file in use stays.

## 7. The Disk page (v0.0.3, "A Disk page" of `TODO.md`)

A second tab of **System**: **Disk** (tabs: Overview, Health check, Disk). No new sidebar entry. It shows where the space went and
offers the cleanup that the health check already has. It writes nothing of its own: the only things it changes are the ones the
health groups change, after their approval card (section 1, 4 and 6 apply unchanged). A file or a folder is never deleted from the
usage view; the view offers **Open in the file manager** and **Copy path**.

Code: `kagent_core::health::disk` (file systems), `health/usage.rs` (the usage scan), the tool action `health {action: "disk"}`,
`crates/kagentd/src/disk_api.rs`, `web/src/views/Disk.tsx`.

**File systems.** `df -B1 --output=source,fstype,size,used,avail,target` through the health runner (niced, 20 s) and `parse_df`
(a pure parser; real samples). Only disk file systems are listed (`ext2/3/4`, `btrfs`, `xfs`, `f2fs`, `zfs`, `vfat`, `exfat`, `ntfs`,
`ntfs3`, `fuseblk`, `nfs`, `nfs4`, `cifs`): not `tmpfs`, `devtmpfs`, `proc`, `sysfs`, `overlay`, `squashfs` (snap loop mounts) or `efivarfs`.
A row: source, type, mount point, size, used, free, percent used. The same rows are the file systems of the agent's `disk` action and
the bar chart on the page.

**The usage scan** (`health/usage.rs`), of the home folder or a folder below it (a path that is not the home or under it, after
resolving symlinks, is refused):
- on a click (`POST /api/disk/scan {path?, depth?}`, depth 1 to 4, default 3), one at a time, `DELETE /api/disk/scan` cancels;
- the scan thread is niced (19) and put in the idle IO class by `renice` and `ionice` on its thread id, once per scan; it stops at a
  time limit (default 90 s, `partial: true` and the page says "partial: time limit") and publishes its progress (entries, bytes
  so far, the folder it is in);
- it never follows a symlink (a link counts as itself), never crosses into another file system (the device id of an entry is
  compared with the scan root's), skips an entry that belongs to another user, skips virtual file systems (a path under
  `/proc`, `/sys`, `/dev`, `/run` and a mount of a virtual type), counts a folder it cannot read as unreadable (listed, not an error),
  and sizes a file by the blocks it uses (a sparse file of a terabyte that holds nothing counts for what it holds);
- the result: a tree to the chosen depth (per folder the 24 largest children and an "other" row for the rest), the 20 largest
  folders at any depth, the 20 largest files, totals (bytes, entries, unreadable, skipped), the time taken. It is kept in memory
  until the next scan (a restart forgets it);
- the walk of the guard (`walk.rs`, section 2) is the same code: `size_of` and `largest` stay, the scan adds the tree and the lists.

**The view.** Header: the file systems as bars (mount, used of size, free), the one under the scanned folder marked. Then **Scan the
home folder** (or **Scan again**, **Cancel** while it runs, with the progress text). The result is a treemap drawn in plain SVG
(rectangles by size, the squarified layout, coloured by the top-level folder; dark and light), a click on a folder zooms in (one more
scan of that folder is not needed: the tree has the depth), a breadcrumb zooms out; next to it the list of the largest folders and
files with size and share. Each row of the lists and each rectangle's side panel has **Open in the file manager** (`POST
/api/disk/open {path}`: only a folder under the home, `xdg-open`) and **Copy path**. Below: **What can be freed**: the health groups
that free space (`disk:*`, `ram:leftovers`, `kagent:*`) with their sizes and the same cards (a **Fix...** that asks, the owner
commands, the reasons), from the last health scan; when there is none, a button **Find what can be freed** runs the health scan
(`POST /api/health/scan`). There is no "clean all" and no delete in the usage view.

**The agent.** `health {action: "disk"}` (read-only, like `scan` and `explain`): the file systems, and the largest folders under the
home (the last usage scan when there is one, else the collector of section 2 with its 12 s limit): names and sizes only, no file
contents. It never starts a cleanup; a cleanup is `health fix`.

**Tests.** `parse_df` on real samples (ext4 and btrfs with subvolumes, a snap mount, a tmpfs, a mount with a space in its name); the
scan on temporary trees: sizes and the tree, a symlink loop and a link out of the tree (not followed), a second device (faked by a
device-id function), an unreadable folder, a huge sparse file, another owner's entry (faked by an owner function), a virtual
path, the time limit, cancel, a root outside the home refused; the tool action's text; the routes; `scripts/test-health-web.py`
(the Disk tab, dark and light).

## 8. Tests

Parsers on recorded samples (apt, dnf and pacman machines, no `coredumpctl`, no container tool, an empty result, the triage);
grouping and its words; actions per package manager; every rule of section 6 on temporary folders the test makes (`tempfile`);
backup and undo through `run_undo`; the tool's assessment (read-only for scan and explain, `always_ask` for fix, never "all");
`scripts/test-health-web.py` (dark and light, 73 checks with the Disk tab and the footprint card). Nothing runs a real cleanup; `scenarios.md` S-health.
