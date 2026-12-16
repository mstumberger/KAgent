# Install without root (A-a4, v0.0.3)

`scripts/install.sh` puts an already built release into the owner's home, so the running service never depends on the build folder (on
2026-12-08 a deleted `target/release` broke the owner's running service: the unit pointed into it). It downloads nothing, builds nothing,
needs no root and installs no package. Release binaries, a .deb, an AUR package and a tag are the owner's and are not made here.

## 1. Commands

```
scripts/install.sh [--dry-run] [--restart] [--repo DIR]     install, or update
scripts/install.sh --uninstall [--dry-run]                  take it out again
```

- `--dry-run`: prints every step, one per line, as `would: ...`, and changes nothing (no file, no link, no `systemctl` call that
  writes). It runs the same checks, so a refusal shows too.
- `--repo DIR`: the checkout that holds the build (default: the script's own). Tests use a fake one.
- `--restart`: the owner says the running service may be switched now (section 4).

## 2. What it puts where (all under the owner's home; `HOME`, `XDG_DATA_HOME`, `XDG_CONFIG_HOME` are read, tests set them)

| What | Where |
|---|---|
| a release | `$KAGENT_INSTALL_ROOT` (default `~/.local/lib/kagent`)`/releases/<id>/`: `bin/kagentd`, `bin/kagent`, `bin/kagent-window` (when built), `web/dist/`, `skills/`, `integrations/kagent-for-agents/SKILL.md`, `install.json` |
| the commands | `~/.local/bin/kagentd` and `~/.local/bin/kagent`, links into the release's `bin/` (only a link that is ours, or none, is replaced; a real file there is a refusal) |
| the user unit | `$XDG_CONFIG_HOME/systemd/user/kagentd.service`: the text of `startup_unit.rs` (limits included) for a new one, an existing one keeps every line but `ExecStart=` and `WorkingDirectory=` |
| the menu entries | through `scripts/desktop-integrate.sh` of the repo (its `kagent-open.sh` and icons stay in the repo; the window program is the release's copy, never one under `target/`) |
| the record | `<root>/state`: `current=<id>`, `previous=<id>`; the old unit as `<root>/unit.previous` |

`<id>` is the first 12 characters of the commit the parts were built from. The daemon finds its web files at `<exe>/../web/dist` and its
bundled skills at `<exe>/../skills` (`paths.rs`, next to the layouts of a checkout). The config and data folders (`~/.config/kagent`,
`~/.local/share/kagent`) are never read, written or listed by the script. The release directory is never changed once made: a second
install of the same commit finds it and checks it is the same (sizes and hashes in `install.json`); a different content under the
same id is a refusal, not an overwrite.

## 3. The checks (before anything is written; a failed check stops, nothing is half done)

1. **Not root**: `id -u` is 0: refused ("run it as yourself: this script puts files in your home, never in the system").
2. **The parts exist**: `target/release/kagentd`, `target/release/kagent`, `web/dist/index.html`, and they run (`kagentd --version`).
3. **They belong together, the same commit**: the tree is a git checkout with no uncommitted change under `crates/`, `Cargo.toml`,
   `Cargo.lock` and `web/src` (what a build is made from: the deploy rule is "only from version control"), and both the binaries
   and `web/dist/index.html` are newer than the last commit that touched their sources (`git log -1 --format=%ct -- crates Cargo.toml
   Cargo.lock`, and `-- web/src web/package.json web/pnpm-lock.yaml`). A binary older than its sources, or a web build older than
   the binary's sources, is "stale: build again". `install.json` records that commit.
4. **Not from the build folder**: the unit never names a path under `target/`; every file is copied into the release.
5. The skill's `apiVersion` line equals `API_VERSION` of `crates/kagentd/src/agent_api/wrap.rs` (a mismatch is a refusal: the pieces were
   not made together).

## 4. The switch, and a running service

A release is staged first (copied, not linked in): nothing the service runs changes. Then:

- **The service is not running** (or `systemctl` says inactive): the unit is written, the links are made, the service is started
  (`systemctl --user daemon-reload`, `enable --now`), and the script waits up to 20 seconds for the daemon to answer on
  `127.0.0.1:${KAGENT_PORT:-7878}` (any HTTP answer).
- **The service is running**: the script says so ("kagentd is running from <old path>: switching restarts it") and switches only with
  `--restart`; without it, it stops after staging and prints the one command that switches. A replaced file under a running service
  is never silent: the old release is not touched at all, only the unit's `ExecStart` and the links move, and the restart is named.
- **It does not answer**: the old unit is put back from `unit.previous`, the links go back to the previous release, the service is
  restarted with the old binary, the failure and the daemon's last journal lines (`journalctl --user -u kagentd -n 20`) are printed, the exit code is 1. The
  previous release is kept for this. Releases other than the current and the previous are removed after a good switch, only inside
  `<root>/releases/`, never one that the unit names.

## 5. Uninstall

Stops and disables the service (named in the output), removes the unit, the links that point into the install root, the menu entries
(`desktop-integrate.sh --uninstall`) and `<root>/`. It **leaves config and data**: `~/.config/kagent`, `~/.local/share/kagent`, the
agent token files. It says what stays.

## 6. Privileged parts are printed

The root helper `kagent-priv` is never installed by this script. At the end it prints the commands the owner runs himself (the build and
`sudo install` of `priv-ops.md` section 6.8, which first check that `crates/kagent-priv` and `Cargo.lock` are committed), and says whether
a helper is present at `/usr/local/libexec/kagent-priv`.

## 7. Tests (`scripts/test-install.sh`, run by the gate)

Everything runs in a temporary directory: `HOME` and the `XDG_*` folders point into it, a fake `systemctl`, `journalctl`, `curl`, `id`
(for the root case) and `update-desktop-database` are first on `PATH`, and the "build" is a fake git checkout with fake `kagentd` and
`kagent` programs. A test lists every file of the real home and of `/etc` before and after (and the real `~/.config/systemd/user`)
and checks that nothing outside the temporary folder changed. The cases: dry run changes nothing and prints each step; a root user is
refused; a missing, stale or dirty build is refused; a fresh install makes the layout; a second install of another commit keeps the
old release and moves the links; a running service is not switched without `--restart` and is with it; a daemon that does not answer
is put back (the unit, the links, the restart); a unit written has no path under `target/`; the uninstall leaves a file in the fake
config and data folders; the skill's `apiVersion` matches the constant. A real home, a real systemd and the real service are not
touched; the real run is the owner's.
