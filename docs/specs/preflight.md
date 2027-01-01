# Preflight: what is missing before the build (v0.0.4)

`scripts/preflight.sh` answers one question for somebody who has just cloned KAgent: "will the build and the first start work on this
machine, and if not, what is missing?". Before it, the first sign of a missing tool was a compiler error some minutes into
`cargo build`, or a first start that could not keep a key.

**The principle: it only looks.** It installs nothing, writes no file, starts no service, asks no daemon, uses no network and never runs
`sudo`. It does not print the commands of a package manager either: the names of packages differ per distribution, so it names the
tool and what it is for, and the owner installs it their own way.

## 1. Command

```
scripts/preflight.sh [--repo DIR]
```

- `--repo DIR`: the checkout to look at (default: the script's own). Tests use a made-up one.
- Exit status: 0 when nothing that the build needs is missing, 1 when something is, 2 for an argument it does not know.

## 2. What it prints

One line per check, in three groups, then one last line with the count:

```
ok       the tool is there (with its version when it has one)
missing  the build or the first start cannot work without it; the line says what it is for
note     KAgent works without it, with a limit the line names
```

Only `missing` lines change the exit status. Text goes to standard output, with no colour and no cursor codes, so it can be pasted into an
issue.

## 3. The checks

Every tool is looked for on `PATH` only (`command -v`), so the answer is the one the build itself would get.

**To build** (a `missing` here fails the run):

| Check | Why, and where the fact comes from |
|---|---|
| `systemctl` | KAgent needs systemd; systems without it are not supported (README, Requirements) |
| `cargo` and `rustc` | the build. The version must be at least `rust-version` of the workspace `Cargo.toml`, read from that file and never written into the script. `cargo` not on `PATH` but present in `~/.cargo/bin` or in a toolchain under `~/.rustup/toolchains`: still `missing` (the build command would not find it), and the line names the folder to put on `PATH` |
| a C compiler (`cc`, `gcc` or `clang`) | two crates compile C while building: the bundled SQLite (`rusqlite` with `bundled`) and `ring` |
| `node` and `pnpm` | the window (`web/`). No minimum version is stated in the repository, so none is checked; the version is shown |

**For the first start** (notes):

| Check | Note when it is not there |
|---|---|
| `git` | the build carries no commit, and `scripts/install.sh` refuses such a build (`install.md` section 3) |
| `python3` | `scripts/install.sh` and the gate need it |
| a browser | a Chromium-family one (`brave-browser`, `brave`, `google-chrome`, `chromium`, `chromium-browser`, `microsoft-edge`: the list of `scripts/kagent-overlay.sh`) shows the window as an app; with only `firefox` or `xdg-open` the page opens in a normal window; with none the link is opened by hand |
| a package manager (`apt-get`, `dnf`, `dnf5`, `pacman`) | the package tools have nothing to work with (`platform.md`) |
| a keyring (Secret Service) | `busctl --user list` is read for `org.freedesktop.secrets`. Not there: keys of providers are kept in the desktop keyring, so one is needed before a cloud key is saved. `busctl` not there, or no answer: "could not be asked", never "missing" |
| `pw-record` and `pw-play` | voice in the daemon needs them (`voice-audio.md`); voice in the page does not |
| the desktop (`XDG_CURRENT_DESKTOP`) | KDE: the tested one. GNOME: supported with limits. Anything else, or not set: diagnostics, changes, watchers and voice, fewer window features (README, Requirements) |

**Where the checkout stands** (one line): no build yet, the daemon built but not the window, or both built, each with the next command.

## 4. What it never does

- No write: no lock, no cache, no temporary file. The version of a tool is asked with `--version` and nothing else.
- No question to a running KAgent, and the token file is never read.
- No `sudo`, no install, no network.
- What a tool prints is data: only a version number (`[0-9]+(\.[0-9]+)*`) is taken from it, so a tool's output can put no other text
  into the report.

## 5. Tests (`scripts/test-preflight.sh`, run by the gate's suites step)

Everything runs with an empty environment, a temporary `HOME`, a made-up checkout and a `PATH` that holds only plain tools and
stand-ins, so the real machine's tools cannot be found and nothing of the real session is asked. The cases: a machine with everything
(exit 0, no `missing`); nothing but the plain tools (exit 1, every build tool named); `cargo` only under `~/.cargo/bin` and only in a
rustup toolchain (missing, with the folder named); a Rust older than `rust-version`, equal to it and newer; a `rust-version` the
checkout does not state; `gcc` alone as the compiler; only Firefox; no keyring, and a `busctl` that fails; each desktop; the three
states of the checkout; an unknown argument (exit 2); a tool whose `--version` prints a hostile line (nothing but the number shows);
and that the run left no new file in the temporary home or the checkout.
