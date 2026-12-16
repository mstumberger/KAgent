# Install without root (A-a4, v0.0.3)

`scripts/install.sh` puts an already built release into the owner's home, so the running service never depends on the build folder (on
2026-12-08 a deleted `target/release` broke the owner's running service: the unit pointed into it). It downloads nothing, builds nothing,
needs no root and installs no package. Release binaries, a .deb, an AUR package and a tag are the owner's and are not made here.

**The principle: check everything first, change second, and after any failure the state is exactly the one before.** A failure is a
refused check, a daemon that does not come up, an error of any command, and an interrupt (Ctrl+C, a TERM): a `trap` puts everything back.

## 1. Commands

```
scripts/install.sh [--dry-run] [--restart] [--force] [--with-window] [--repo DIR]   install, or update
scripts/install.sh --uninstall [--dry-run]                                         take it out again
```

- `--dry-run`: every step as `would: ...`, nothing changed (not even a lock file or a folder). It runs the same checks, so a refusal shows.
- `--repo DIR`: the checkout that holds the build (default: the script's own). Tests use a fake one.
- `--restart`: the owner says a running service may be switched now (section 4).
- `--force`: only for "KAgent could not be asked whether it is idle" (section 4); it never overrides a busy KAgent.
- `--with-window`: also copy `window/target/release/kagent-window`. The window program has no stamp of its commit (it is a separate
  workspace), so it is never installed without this flag.

## 2. What it puts where

| What | Where |
|---|---|
| a release | `$KAGENT_INSTALL_ROOT` (default `~/.local/lib/kagent`)`/releases/<id>/`: `bin/kagentd`, `bin/kagent`, `web/dist/` (with `build.json`), `skills/`, `integrations/kagent-for-agents/SKILL.md`, `install.json`, `.kagent-release` (its marker); not writable by group or others |
| its list | `<root>/manifest/<id>.list`: one line per file and folder the release holds (`F path`, `D path`). Written when the release is made; the only thing that is ever removed of a release |
| the commands | `~/.local/bin/kagentd` and `~/.local/bin/kagent`, links into the release's `bin/` (only a link of this install, or none, is replaced; a real file there is a refusal) |
| the user unit | `$XDG_CONFIG_HOME/systemd/user/kagentd.service`: the text of `startup_unit.rs` (limits included) for a new one; an existing one keeps every line but `ExecStart=` and `WorkingDirectory=` |
| the owner's unit | `<root>/unit.original` (or `<root>/unit.none` when there was none): saved ONCE, at the first install, and never replaced; `--uninstall` puts it back |
| the record | `<root>/state` (`current=`, `previous=`), `<root>/.kagent-install` (the install folder's marker), `~/.local/state/kagent-install.lock` (`flock`: two runs at once refuse) |
| the menu entries | through `scripts/desktop-integrate.sh` of the repo (its `kagent-open.sh` and icons stay in the repo; no window program unless `--with-window`) |

`<id>` is the first 12 characters of the commit the parts were built from. The daemon finds its web files at `<exe>/../web/dist` and its
bundled skills at `<exe>/../skills` only when the release's marker file stands there and neither the release folder, its `bin/` nor the
marker is writable by group or others (`paths.rs installed_release`). KAgent's write tools refuse the install folder like `<data>/runs`
(`protect.rs`). The config and data folders (`~/.config/kagent`, `~/.local/share/kagent`) are never written or listed; the config's
`token` is read once to ask the daemon (section 4), never printed and never on a command line (it goes to `curl` on standard input).
A release directory is never changed once made.

## 3. The checks (before anything is written; a failed check stops and nothing is half done)

1. **Not root**: `id -u` is 0: refused.
2. **The install folder is one**: absolute, only `A-Za-z0-9_./+-` (a unit file cannot carry other characters safely: no space, `&`, `%`,
   `$`), no `.` `..` `//` part, its name is `kagent`, it is not `$HOME` or a parent of it, not a symlink and not reached through one
   (`realpath -m` equals it), and, when it exists and is not empty, it holds this script's marker. Otherwise nothing happens, for install
   and for uninstall alike (`KAGENT_INSTALL_ROOT=$HOME` deletes nothing).
3. **The parts exist and belong together, the same commit**: `kagentd --version` and `kagent --version` print
   `<program> <version> commit <12 characters> <clean|dirty|unknown>` (`build.rs`, no dependency; it runs again when HEAD moves or a
   source changes; a build without git says `unknown`), `web/dist/build.json` holds `{"commit", "dirty"}` (`web/stamp.mjs`, run by
   `pnpm build`). All three must name HEAD of the checkout and be clean; a binary built before the commit moved, from uncommitted
   changes, or an old build with no stamp is refused with what to do. File times are not used. `skills/` and
   `integrations/kagent-for-agents/` must be committed (they are copied from the tree).
4. **No links in what is copied** (`web/dist`, `skills/`), no file name with a line break.
5. The skill's `apiVersion` line equals `API_VERSION` of `crates/kagentd/src/agent_api/wrap.rs`.
6. **An existing release of this commit** must be this build in every file (a content hash of the programs, the web tree, the skills and
   the skill) and hold nothing that is not in its list; else a refusal (nothing is overwritten).
7. **The unit and the links**: a unit that is a symlink, has no or several `ExecStart=` lines, or has a drop-in (`kagentd.service.d`)
   that sets `ExecStart=` or `WorkingDirectory=` (it would override the switch) is refused; a link name that is taken by something
   that is not a link of this install is refused. Drop-ins with limits only are fine.
8. **A running service and `--restart`**: KAgent is asked over `GET /api/state` (the owner's token, from the config folder) whether it
   is idle. A running turn or an open approval is refused ("KAgent is busy"); if it cannot be asked (no token, no answer) the message
   says so and `--force` is required.

## 4. The switch

A release is staged first (copied beside the running one, never over it); nothing the service runs changes. Then:

- **The service is running and `--restart` is not given**: the script says so ("kagentd is running: switching restarts it, so nothing was
  switched"), keeps the staged release and stops, exit 0.
- **Otherwise**: a snapshot of the unit, the links, the state file and whether the service was active and enabled is taken; the owner's
  unit is saved once; the links, the state and the unit are written (the unit last of the files); `daemon-reload`; `restart` (running) or
  `enable` and `start`; then, up to 20 seconds, "answers" means: **the process of the unit (`MainPID`) holds the port** (looked up in
  `/proc/net/tcp` and the process's file descriptors) **and the daemon, asked with the token, reports the commit of this release**
  (`buildCommit` of `GET /api/state`). Any HTTP answer from anyone else does not count. `curl` has a time limit.
- **On any failure or interrupt** the unit, the links and the state are restored from the snapshot, `daemon-reload` runs, the service is
  restarted (it was running) or stopped (it was not), enabled or disabled as before, the new release (made by this run) and every
  folder this run made are removed, and the daemon's last journal lines are printed; exit 1 (130 or 143 for an interrupt).
  A first install over the owner's old service (the unit runs from `target/release`) is restored the same way.
- After a good switch: the menu entries, and the removal of the releases other than the current and the previous, each by its list.

## 5. Uninstall

Needs the marker. Stops and disables the service (named in the output), puts the owner's unit back (`unit.original`; or removes the
unit when there was none), removes the two links when they are links of this install, removes the menu entries, removes every release
**by its list** (a file that is not on a list stays, and is said), removes the records and the install folder when it is empty. It
**leaves config and data**: `~/.config/kagent`, `~/.local/share/kagent`, the agent token files. Every `rm` and `mv` of the script
goes through a guard that accepts only paths inside the install folder, the unit folder, the links folder or the lock's folder.

## 6. Privileged parts are printed

The root helper `kagent-priv` is never installed by this script. At the end it prints the commands the owner runs himself (the build and
`sudo install` of `priv-ops.md` section 6.8, which first check that `crates/kagent-priv` and `Cargo.lock` are committed), and says whether
a helper is present at `/usr/local/libexec/kagent-priv`.

## 7. Tests (`scripts/test-install.sh`, run by the gate)

Everything runs in a temporary directory: `HOME` and the `XDG_*` folders point into it; `PATH` holds only plain tools and stand-ins for
`systemctl`, `journalctl`, `id` and `update-desktop-database` (so a real `systemctl` cannot even be found); the daemon is a small python
server on a test port that answers `/api/state` with the commit named by the unit it was started from; the "build" is a fake git
checkout. The cases: refusals (root, no build, a dirty, an old or another-commit build, web files without a stamp or of another commit,
another apiVersion, skills that differ from the commit, a link in the web files); the dry run; a fresh install; the same build again; a
release with a stray file; a running service not switched without `--restart`, refused while a turn runs and when it cannot be asked;
the switch; a daemon that does not come up, one that reports another commit, an answer from a process that is not the unit's (each puts
everything back, new release gone); a re-run after those failures; a foreign file where a link goes (unit and links as before); a
drop-in that sets `ExecStart`, one with limits only, a unit that is a symlink, an install folder with a space or `&`; an interrupt in the
middle of the switch and two runs at once; a first install over the owner's own service that fails, then succeeds, then a second install
(the saved original is never replaced); uninstall (the owner's unit back, only what the lists name, a stray file kept, config and data
kept); `KAGENT_INSTALL_ROOT` set to `$HOME`, `$HOME/`, `~/.local/lib`, a folder not named `kagent`, `/`, a relative path, a `..` path, a
folder without the marker, a symlink: all refused with nothing removed; the skill matches the constant. Two checks prove that nothing
outside the temporary folder was touched: the real systemd user folder, `~/.config/autostart`, `~/.local/{bin,lib,state,share/applications,share/icons}`
and the kagent config and data are listed before and after, and the real `systemctl` was never reachable. The real home, systemd and
service are the owner's to try.
