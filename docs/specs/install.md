# Install without root (A-a4, v0.0.3)

`scripts/install.sh` puts an already built release into the owner's home, so the running service never depends on the build folder (on
2026-12-08 a deleted `target/release` broke the owner's running service: the unit pointed into it). It downloads nothing, builds nothing,
needs no root and installs no package. Release binaries, a .deb, an AUR package and a tag are the owner's and are not made here.

**The principle: check everything first, change second, and after any failure the state is exactly the one before.** A failure is a
refused check, a daemon that does not come up, an error of any command, and an interrupt (Ctrl+C, a TERM): a `trap` puts everything back.
**A kill (`kill -9`, a power cut) is a failure too**, and no trap runs then, so the design does not rely on the trap: every change is
recorded on disk before it is made, the next run reads the record and puts back (or finishes) what was cut off, and `--uninstall`
touches the owner's unit, links, menu entries and service only when a record on disk proves that this script switched them (section 4a).

## 1. Commands

```
scripts/install.sh [--dry-run] [--restart] [--force] [--with-window] [--with-apk FILE] [--repo DIR]   install, or update
scripts/install.sh --uninstall [--dry-run] [--force]                               take it out again
```

- `--dry-run`: every step as `would: ...`, nothing changed (not even a lock file or a folder). It runs the same checks, so a refusal shows.
- `--repo DIR`: the checkout that holds the build (default: the script's own). Tests use a fake one.
- `--restart`: the owner says a running service may be switched now (section 4).
- `--force`: only for "KAgent could not be asked whether it is idle" (section 3, check 8); it never overrides a busy KAgent.
- `--with-apk FILE`: also put the owner's signed app and its description (`FILE` with `.json` for `.apk`) into the release, as `apk/kagent.apk` and `apk/kagent.json`: the Gateway offers them to
  the paired phones (`remote.md` sections 8.5 and 14.1). Refused unless the description is whole, names HEAD and has the size and the SHA-256 of the file. A release that was installed without one is not changed.
- `--with-window`: also copy `window/target/release/kagent-window`. The window program has no stamp of its commit (it is a separate
  workspace), so it is never installed without this flag.

The script is `scripts/install.sh` (the flow) and `scripts/install-lib.sh` (the guards, the records, the questions to the daemon), with `scripts/install-units.sh` (the two units).
It needs `python3` (it reads the daemon's answers as JSON).

## 2. What it puts where

| What | Where |
|---|---|
| a release | `$KAGENT_INSTALL_ROOT` (default `~/.local/lib/kagent`)`/releases/<id>/`: `bin/kagentd`, `bin/kagent`, `bin/kagent-gateway`, `web/dist/` (with `build.json`), `skills/`, `integrations/kagent-for-agents/SKILL.md`, `install.json`, `.kagent-release` (its marker); not writable by group or others |
| its list | `<root>/manifest/<id>.list`: one line per file and folder the release holds (`F path`, `D path`). Written BEFORE the release is moved into place; the only thing that is ever removed of a release |
| the commands | `~/.local/bin/kagentd` and `~/.local/bin/kagent`, links into the release's `bin/` (only a link of this install, or none, is replaced; a real file there is a refusal) |
| the user unit | `$XDG_CONFIG_HOME/systemd/user/kagentd.service`: the text of `startup_unit.rs` (limits included) for a new one; an existing one keeps every line, and its `ExecStart=` keeps its prefix and its arguments: only the program becomes `<release>/bin/kagentd`; `WorkingDirectory=` becomes the release |
| the Gateway's unit | `$XDG_CONFIG_HOME/systemd/user/kagent-gateway.service` (remote access, `remote.md` section 14): written at a switch, **never enabled and never started by this script**; an existing one keeps every line but `ExecStart=`. No link in `~/.local/bin` |
| the switch's record | `<root>/.txn/` while a switch runs (section 4a) |
| the owner's things before the first install | `<root>/original/`: the record of the first good switch, kept: the unit, the Gateway's unit, the two links, the menu entries (`kagent.desktop`, `kagent-talk.desktop`, `kagent-window.desktop`, the icon, the KRunner file, the `kagent-window` link) as they were, and whether the service and the Gateway were running and enabled. Never replaced; `--uninstall` puts all of it back |
| the state | `<root>/state` (`current=`, `previous=`), `<root>/.kagent-install` (the install folder's marker, written before anything else in the folder), `~/.local/state/kagent-install.lock` (`flock`: two runs at once refuse; install and uninstall alike) |
| the menu entries | through `scripts/desktop-integrate.sh` of the repo (its `kagent-open.sh` and icons stay in the repo; no window program unless `--with-window`) |

`<id>` is the first 12 characters of the commit the parts were built from. The daemon finds its web files at `<exe>/../web/dist` and its
bundled skills at `<exe>/../skills` when the release's marker file stands there and neither the release folder, its `bin/` nor the
marker is writable by group or others (`paths.rs installed_release`); **then only those two places count** (no `../../web/dist`, no
working folder, no `/usr/share/kagent/skills`), even when one of them is missing. KAgent's write tools refuse the install folder like
`<data>/runs` (`protect.rs`). The config and data folders (`~/.config/kagent`, `~/.local/share/kagent`) are never written or listed; the
config's `token` is read by the question helper to ask the daemon (section 3), never printed and never on a command line. A release
directory is never changed once made.

**`<repo>/target/release` after an install.** The unit, the two commands and the menu entries no longer use it: it may be deleted
(`cargo clean`) at once. The menu entries run `<repo>/scripts/kagent-open.sh` and `kagent-overlay.sh` and show `<repo>/assets/icons`, so
the checkout itself stays; `kagent-overlay.sh` starts `~/.local/bin/kagentd` first when the daemon is down (before this, a menu without
`~/.local/bin` on its PATH fell back to `target/release`). Two things still name the build folder: the saved original unit (`--uninstall`
puts it back; it is started only when its program still exists, and it is said when it does not), and a `~/.local/bin/kagent-window`
link that `desktop-integrate.sh` made earlier into `<repo>/window/target/release` (the end text names it; `--with-window` copies the window
into the release instead). The end text of the script says the same.

## 3. The checks (before anything is written; a failed check stops and nothing is half done)

1. **Not root**: `id -u` is 0: refused.
2. **The install folder is one**: absolute, only `A-Za-z0-9_./+-` (a unit file cannot carry other characters safely: no space, `&`, `%`,
   `$`), no `.` `..` `//` part, its name is `kagent`, it is not `$HOME` or a parent of it, not a symlink and not reached through one
   (`realpath -m` equals it), and, when it exists and is not empty, it holds this script's marker. Otherwise nothing happens, for install
   and for uninstall alike (`KAGENT_INSTALL_ROOT=$HOME` deletes nothing).
3. **The parts exist and belong together, the same commit**: `kagentd --version`, `kagent --version` and `kagent-gateway --version` print
   `<program> <version> commit <12 characters> <clean|dirty|unknown>` (`build.rs`), `web/dist/build.json` holds `{"commit", "dirty"}`
   (`web/stamp.mjs`). All four must name HEAD of the checkout and be clean; a binary built before the commit moved, from uncommitted
   changes, or an old build with no stamp is refused with what to do. File times are not used. `skills/` and
   `integrations/kagent-for-agents/` must be committed (they are copied from the tree). **After the copy the copied programs are asked
   again** and the copy's content hash must equal the build's: a copy that names another build is refused and removed.
4. **No links in what is copied** (`web/dist`, `skills/`), no file name with a line break.
5. The skill's `apiVersion` line equals `API_VERSION` of `crates/kagentd/src/agent_api/wrap.rs`.
6. **An existing release of this commit** must be this build in every file (a content hash of the programs, the web tree, the skills and
   the skill) and hold nothing that is not in its list; else a refusal (nothing is overwritten).
7. **The unit, the links and the menu paths**: a unit that is a symlink; that has no or several `ExecStart=` lines; a line continued with
   a backslash; `ExecStart`/`WorkingDirectory` written with spaces around `=`; an `ExecStart=` that is quoted or holds a quote; one whose
   program is not named `kagentd`; or a drop-in (`kagentd.service.d`) that sets `ExecStart=` or `WorkingDirectory=`: refused (what
   cannot be kept exactly is refused, never changed). A link name taken by something that is not a link of this install, or a menu path
   that is a folder: refused. Drop-ins with limits only are fine. The Gateway's unit: the same refusals, and it must have the one line
   `ExecStart=<folder>/kagent-gateway run`, with nothing before the program and nothing after `run` (the Gateway takes no setting as an argument).
8. **A running service and `--restart`** (and every `--uninstall` while the service runs): KAgent is asked whether it is idle, from what
   it already reports, by `python3 -I` reading JSON (never a pattern over text): `GET /api/state` (`running`, `pendingApprovals`),
   `GET /api/runs` (a run in `planning` or `working`: a desk build is a run), `GET /api/self-queue` (`running`), and for each ticket
   with a kind `GET /api/tickets/<key>/desk` (`phase: planning`: a desk plan). A route that a KAgent does not have (404) asks nothing; any
   other answer, an answer that is not the expected JSON, no token or no daemon is "could not be asked" and needs `--force`. Busy is
   refused ("KAgent is busy: ...") and `--force` does not change that. **The token goes to KAgent only**: it is sent only after the
   process of the unit (`MainPID`) is proven to hold the port (a foreign process there is "could not be asked" and never sees it), straight
   to `127.0.0.1` with no proxy whatever `http_proxy` says (`ProxyHandler({})`), and a redirect is never followed (an answer that cannot be
   read). The same holds for the commit asked after a switch.

## 4. The switch

A release is staged first: copied to `releases/.stage-<id>`, asked again (check 3), its list written (to a new name, moved into place),
then the folder moved to `releases/<id>` by one rename. Nothing the service runs changes. Then:

- **The service is running and `--restart` is not given**: the script says so ("kagentd is running: switching restarts it, so nothing was
  switched"), keeps the staged release and stops, exit 0. Nothing of the owner's was touched, and no record says otherwise: a later
  `--uninstall` removes only the release and the folder.
- **Otherwise**: the record of the switch is made (4a); the links, the state, the unit and the Gateway's unit are written, each to a new name moved over the
  old one (the units last); `daemon-reload`; `restart` (running) or `enable` and `start`; then, up to 20 seconds, "answers" means: **the
  process of the unit (`MainPID`) holds the port** (looked up in `/proc/net/tcp` and the process's file descriptors) **and the daemon,
  asked with the token, reports the commit of this release** (`buildCommit`). Any HTTP answer from anyone else does not count. Then the
  Gateway is restarted **when it was running**; when it was stopped it stays stopped.
- **The commit of the switch**: the record becomes `<root>/original` by one rename (the first good switch) or goes (any later one). Until
  that rename the switch is not done; after it, a failure changes nothing of it.
- **On any failure or interrupt** before that: everything the record names is put back from it (below), the new release (made by this
  run) and every folder this run made are removed, and the daemon's last journal lines are printed; exit 1 (130 or 143 for an interrupt).
- After a good switch: the menu entries, and the removal of the releases other than the current and the previous, each by its list.
  A release that the unit or a link names is never removed, whatever asks for it.

### 4a. Records, and what a killed run leaves

**A record** is a folder with, for each path a switch or the menu script can change (the unit, the Gateway's unit, `~/.local/bin/kagentd`, `kagent` and
`kagent-window`, the three menu entries, the icon, the KRunner file): a copy with mode and times (`<name>.file`), the target of a link
(`<name>.link`) or that there was none (`<name>.none`); the same for the state file; and `flags` (`active=`, `enabled=`, `gateway_active=`, `gateway_enabled=`). It is written in
`<root>/.txn.new` and becomes `<root>/.txn` by ONE rename, before the first change of the switch. So a `.txn` is always whole.

**What the script wrote** is noted too, before it writes it: `<name>.wrote-file` (the unit as written), `<name>.wrote-link` (a link's
target) in the switch's record, and at the commit in `<root>/wrote`, which after the menu script also notes what is then at the menu
entries, the icon, the KRunner file and the `kagent-window` link (`.wrote-none` when nothing). `--uninstall` removes `<root>/wrote` last.

**Putting back** a record: when the service was not running then, it is stopped first (and disabled first when there was no unit); every
path is made what the record says (a copy or a link written beside it and moved over it; a `.none` removes what is there, the two command
links only when they are links of this install, a menu entry, the icon or the KRunner file only when it is what the script wrote: anything
else stays where it is, with a line); the state likewise; `daemon-reload`; enabled or disabled as then; restarted when it was
running. Each step is done again by a re-run, so a putting back that was itself killed is finished by the next run. The record is removed
(its own file names only, then the empty folder) only after every step succeeded; otherwise it stays and the script says so.

**The Gateway in a record.** It is put back as the service is: stopped when it was not running then, disabled when there was no unit, restarted
when it was running. A record that a script of before the Gateway made says nothing about its unit and is still whole: the unit then goes only
when `<root>/wrote` or the record notes that this install wrote it, else it is left alone.

**An edit of the owner is never lost.** Before a path is replaced or removed by a putting back (after a kill, or by `--uninstall`), what
is there is compared with the record and with what the script wrote. When it is neither (the owner changed the unit, a link or a menu
entry after the switch), it is first copied beside it as `<name>.kagent-yours` (`.kagent-yours.1`, `.2`, ... when that name is taken,
never over an existing copy; a copy of the same content is not made twice by a re-run), and one line says so ("kept your version beside:
..."). systemd loads no unit by that name. **A unit kagentd rewrote itself is ours**: at every start with autostart on, `startup.rs`
`apply_autostart` rewrites `ExecStart` to `<exe> serve`; a unit that differs from what the script wrote only in that line, and that line
starts `bin/kagentd` of a release of this install, makes no copy.

**At the start of every run** (install and uninstall, under the lock): files written beside their place (`*.kagent-new`) are removed; a
`releases/.stage-*` copy is removed; a release folder of this script (its marker inside) that has no list and that nothing names is
removed (only the script of before this design could leave one); a `.txn.new` is removed (nothing was changed after it was begun); a
`.txn-done` (a later switch that was done) is removed; a `.txn` is **put back** (a running service: only with `--restart`, or by
`--uninstall`, and only when KAgent is idle); one that is not whole (it cannot be, by the rename) is refused with a plain message and
never deleted. An install finds `<root>/original.gone` (an uninstall that was cut off) and refuses: run `--uninstall` again.

**Why this design**: whole classes of faults are impossible by it. The owner's things are never changed without a whole record on disk
first; a release folder is never in place without its list; the proof that the script switched the owner's service is a folder that only
a good switch can make; and every step of putting back and of uninstalling can simply be done again. `scripts/test-install.sh` kills the
script at every one of these steps (section 7).

## 5. Uninstall

Needs the marker (a folder without it that is empty, and the lock file, are what a run killed before its marker leaves: both are
removed). Takes the lock like an install. Before anything: when the saved original unit starts a program that no longer exists, it says
so ("... which no longer exists: the unit is put back, but the service is neither started nor enabled"). When the service runs, KAgent is asked whether
it is idle (section 3, check 8; `--force` when it cannot be asked). Then the start of every run (4a). Then:

- **`<root>/original` exists** (the script switched the owner's service once): it is put back like a record (4a): the unit, the links, the
  menu entries byte for byte as before the first install, the service enabled or not and running or not as it was then (neither started
  nor enabled when its program is gone; what the owner changed since is kept beside, 4a). Then `original` becomes `original.gone` by one rename.
- **It does not exist** (only staged, or every switch was put back): the unit, the links, the menu entries and the service are not touched
  at all, and the script says so.

Then every release **by its list** (a file that is not on a list, or that is reached through a link, stays and is said), the records,
the marker, the install folder when it is empty, and the lock file. It **leaves config and data**: `~/.config/kagent`,
`~/.local/share/kagent`, the agent token files, and of remote access `<config>/gateway/`, `gateway-key.json` and `remote-devices.json`; the
script says so and names the button that revokes the Gateway key (Settings -> Remote access -> Revoke the Gateway key). A GNOME shortcut that `desktop-integrate.sh` added is not undone (it is in Settings).

**The guards.** Every `rm`, `mv` and write of the script goes through a guard: a path inside the install folder, the unit folder, the links
folder, the lock's folder, `~/.local/share/applications`, the icon folder or the KRunner folder, never the folder itself, and **the real
path of its folder must be where the text says** (`realpath` of the folder equals the real place plus the rest of the text): a link
anywhere below a place, inside a release too, is refused. A list line that goes through such a link removes nothing and is said. A whole
folder is removed (`rm -r`, which follows no link inside) only for a `.stage-*` copy or a listless release of this script, after the same
check.

## 6. Privileged parts are printed

The root helper `kagent-priv` is never installed by this script. At the end it prints the commands the owner runs himself (the build and
`sudo install` of `priv-ops.md` section 6.8, which first check that `crates/kagent-priv` and `Cargo.lock` are committed), and says whether
a helper is present at `/usr/local/libexec/kagent-priv`.

## 7. Tests (`scripts/test-install.sh`, run by the gate)

Everything runs in a temporary directory (`scripts/test-install-lib.sh`): `HOME` and the `XDG_*` folders point into it; `PATH` holds only
plain tools and stand-ins for `systemctl`, `journalctl`, `id` and `update-desktop-database` (so a real `systemctl` cannot even be found);
the daemon is a small python server on a test port that answers `/api/state` with the commit named by the unit it was started from, and
`/api/runs`, `/api/self-queue`, `/api/tickets` and a desk view as files in the test folder say; the "build" is a fake git checkout whose
`desktop-integrate.sh` writes one menu entry. The cases of before: refusals (root, no build, a dirty, an old or another-commit build, web
files without a stamp or of another commit, another apiVersion, skills that differ from the commit, a link in the web files); the dry run;
a fresh install; the same build again; a release with a stray file; a running service not switched without `--restart`, refused while a
turn runs and when it cannot be asked; the switch; a daemon that does not come up, one that reports another commit, an answer from a
process that is not the unit's; a re-run after those failures; a foreign file where a link goes; drop-ins; a unit that is a symlink; an
install folder with a space or `&`; an interrupt in the middle and two runs at once; a first install over the owner's own service that
fails, then succeeds, then a second install; uninstall; `KAGENT_INSTALL_ROOT` set to `$HOME`, `$HOME/`, `~/.local/lib`, a folder not
named `kagent`, `/`, a relative path, a `..` path, a folder without the marker, a symlink; the skill matches the constant.

`scripts/test-install-kill.sh` (sourced by it) adds **the owner's real case**: an enabled, running unit of their own whose `ExecStart`
is in `<repo>/target/release`, a menu entry of their own, no earlier install. A first run without `--restart` only stages and
`--uninstall` then leaves everything as it was; `--restart` and `--uninstall` put back the unit, the menu entry, the links and the service
(enabled and running) **byte for byte** (every file's mode, time and content, every folder and link of the home, the service's flags and
the program that answers); the owner's program gone: said first, not started; `ExecStart` arguments kept, a continued line refused;
busy with a workflow run, a desk plan, the self queue: refused, install and uninstall; an answer that is not JSON: `--force`; a KAgent
without the runs and self-queue routes; uninstall under another run's lock: refused; a release without its list; a list line through a
linked folder of a release; a copied program that names another commit.

`scripts/test-install-edits.sh` (sourced after it) adds **the owner's edits**: between install and uninstall, an edited unit (the
original back, the edit in `kagentd.service.kagent-yours`, said), the owner's own link where the script linked (left, said), an edited
menu entry (kept beside), a menu file that was not there before and that the script did not write (left, said), a second copy (a number
added), a unit kagentd rewrote (no copy); between a kill and the next run, an edited unit and an edited menu entry (kept beside, then the
switch goes on) and the owner's link (the run refuses before it writes; the uninstall after it keeps the link). And **the token**: a
foreign process on the port, a redirect to another listener and an `http_proxy` listener, each logging every `Authorization` header,
never see it.

`scripts/test-install-gateway.sh` (sourced after it) adds **the Gateway**: placed with the text of `remote.md` section 14, neither enabled nor
started; an update leaves a stopped one stopped and restarts a running one once; a failed switch and an uninstall put it back or take it out; a
record of before the Gateway; a missing build, another commit's build and units that cannot be kept exactly are refused. The suite takes two
free ports of the system, so two checkouts can run it at once.

`scripts/test-install-apk.sh` (sourced after it) adds **the APK**: in the release and on its list; another commit, another hash, another size, a missing, incomplete or longer description, a link: refused with nothing changed;
the same build again with and without it; and `scripts/describe-apk.py` against stand-ins for the build tools.

**Four suites, side by side.** `scripts/test-install.sh` holds everything above and the putting back that is itself killed.
`scripts/test-install-stops-kill.sh`, `test-install-stops-int.sh` and `test-install-stops-fail.sh` hold the stop loops, one way to stop each. All four source the rig
(`test-install-lib.sh`) and the loops (`test-install-stop-loops.sh`), have a temporary home of their own, and end with the two checks that
nothing outside it was touched.

**The stop loops.** The script has a test hook (`KAGENT_INSTALL_TEST_STOP=N`, `KAGENT_INSTALL_TEST_HOW=kill|int|fail`) that stops it at
its N-th changing step by `kill -9`, by SIGINT, or by making that step fail. It counts **only when the `systemctl` on PATH is the test's
stand-in** (a marker line in it); with any other it does nothing (a case checks that). For each way, the loops stop at step 1, 2, ...
until a run ends before the stop: `install --restart` over the owner's service (17 steps), a first run without `--restart` (6), and
`--uninstall` after a good install (17). After each stop (b) `--uninstall` leaves the owner's unit, links, files and service byte for
byte as before the first install, and, from the same stop again, (a) a re-run reaches a good end (switched, or staged) and its
`--uninstall` puts everything back; for `--uninstall`, a re-run of it does. Two checks prove that nothing outside the temporary folder was
touched: every entry named after kagent in the real systemd user folder, `~/.config/autostart`,
`~/.local/{bin,lib,state,share/applications,share/icons,share/krunner}`, and the existence of the kagent config and data folders, are
listed before and after (other programs write in those places, and the owner's daemon in its own folders, during the minutes of the
run), and the real `systemctl` was never reachable. The real home, systemd and service are the
owner's to try.

**Every `return` names its status.** After a failure or an interrupt the putting back runs inside the script's EXIT trap. There bash 5.1
(Ubuntu 22.04) gives a `return` without a status the one from before the trap, so KAgent's own links were taken for the owner's and kept as
`.kagent-yours`. The stop loops show this only on such a bash, so `test-install.sh` also checks the text of the three script files.
