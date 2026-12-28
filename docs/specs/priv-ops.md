# Spec: root helper `kagent-priv`

The only program that runs as root. Security-critical: keep it small, synchronous,
dependency-light (`serde`, `serde_json`, `regex`, `sha2`, and `libc` for the one packet socket of `net_capture` and its drop of
root, section 9), no network, no shell.

## 1. Invocation

```
sudo -n /usr/local/libexec/kagent-priv            # reads ONE JSON op from stdin
```
- Sudoers drop-in `/etc/sudoers.d/kagent`: `<user> ALL=(root) NOPASSWD: /usr/local/libexec/kagent-priv`
  (exact path, no arguments allowed). Installed by the owner from `kagentd sudoers`.
- stdin max 1 MiB; reject otherwise. stdout: exactly one JSON response line. stderr:
  nothing (all diagnostics go into the response). Exit code 0 when the response was
  written (even for `ok:false`), 2 on unparsable input.
- `SUDO_UID` must be set and match the uid that owns `$HOME` paths in requests; the
  helper never trusts `HOME` from the environment (resolve from `getpwuid(SUDO_UID)`).
- `pkexec` mode: same binary via `pkexec /usr/local/libexec/kagent-priv`
  (uses `PKEXEC_UID` instead of `SUDO_UID`).
- Environment for child commands: cleared, then exactly `PATH=/usr/sbin:/usr/bin:/sbin:/bin`,
  `LC_ALL=C.UTF-8`, `DEBIAN_FRONTEND=noninteractive`, `APT_LISTCHANGES_FRONTEND=none`,
  `NEEDRESTART_MODE=l`, `UCF_FORCE_CONFOLD=1` (`system::CHILD_ENV`; nothing of the
  daemon's environment reaches a child). Children run with absolute program paths, argv
  arrays, never a shell (`shell_root` is the one documented exception: `/bin/bash -c`).
- The sudoers rule names the helper with no arguments, which in sudoers means any
  arguments; the helper takes none (the op is on stdin), so a NEW operation needs no
  change of the sudoers file, only a reinstall of the helper binary (section 6.8).
- Timeouts per op (below); on timeout kill the child and return `code:"timeout"`.

## 2. Request / response

Request: `{"op": "<name>", ...fields}` plus optional `"dryRun": true` (validate and
compute undo, do not execute).

Response:
```json
{"ok": true, "op": "sysctl_set", "stdout": "...", "stderr": "...", "exit": 0,
 "undo": {"op": "sysctl_set", "key": "vm.swappiness", "value": "60", "persist": true},
 "before": "60", "after": "10"}
{"ok": false, "op": "sysctl_set", "code": "invalid_input|not_allowed|failed|timeout|unsupported", "message": "..."}
```
stdout/stderr capped at 64 KiB each (tail kept). `package_update` and `package_upgrade`
(not their dry run) write progress lines BEFORE the response line (section 6.5); every
other op writes exactly one line. The daemon takes the last line that parses as a
response.

## 3. Operations

| op | Fields | Validation | Executes | Undo | Timeout |
|---|---|---|---|---|---|
| `sysctl_set` | `key, value, persist` (default true) | key `^[a-z0-9_]+(\.[a-z0-9_-]+){1,6}$`, must exist under `/proc/sys`; value `^[A-Za-z0-9 _.,:/-]{1,256}$`; deny keys matching `^(kernel\.(modules_disabled|kexec_load_disabled|core_pattern)|kernel\.yama\..*)$` | `/usr/sbin/sysctl -w key=value`; persist: rewrite `/etc/sysctl.d/99-kagent.conf` (replace or append `key = value` line) | old value from `/proc/sys`, same persist flag (and restore previous file content) | 10 s |
| `modprobe` | `module, remove, params{}` | module `^[A-Za-z0-9_-]{1,64}$`; param keys `^[A-Za-z0-9_]{1,64}$`, values `^[A-Za-z0-9_.,:/=-]{0,128}$`; deny modules listed in `deny_modules` (empty by default) | `/usr/sbin/modprobe [-r] module [k=v...]` | load <-> remove (only if state changed) | 30 s |
| `modprobe_conf` | `module, params{}` (empty = delete file) | as above | write `/etc/modprobe.d/kagent-<module>.conf` with `options <module> k=v ...` | previous file content or delete | 5 s |
| `systemctl` | `action, unit` | action in `start stop restart reload enable disable`; unit `^[A-Za-z0-9@_.:-]{1,128}$`; deny stop/disable for `^(dbus|systemd-.*|polkit|ssh|sshd|kagent.*)\.service$` | `/usr/bin/systemctl <action> <unit>` | from `is-active` / `is-enabled` before: start<->stop, enable<->disable; restart/reload: no undo | 60 s |
| `package` (alias `apt`) | `action, packages[], simulate` | action `install|remove`; names `^[A-Za-z0-9][A-Za-z0-9+._@-]{0,99}$`, 1-200 (the agent sends at most 20; undo lists carry dependencies); package manager detected by the helper from /etc/os-release + binaries, never chosen by the caller | dry run first, abort if it fails (dnf: by output text, its exit code is meaningless). apt: `/usr/bin/apt-get -y [-s] install|remove -- <pkgs>`; dnf: `/usr/bin/dnf --assumeno` then `-y install|remove -- <pkgs>`; pacman: `/usr/bin/pacman -S --needed --print` / `-R --print`, then `-S --noconfirm --needed` / `-R --noconfirm` | apt: from the simulate run's `Inst`/`Remv` lines; dnf/pacman: diff of installed names (`rpm -qa --qf %{NAME}`, `pacman -Qq`) before/after. install -> remove what was added, remove -> install what was removed | 600 s |
| `write_file` | `path, content, mode` | path in allowlist (below), content <= 256 KiB, mode `^0[0-7]{3}$` | atomic write (tmp + rename), chown root:root | previous content (or delete if new); backup copy under `/var/lib/kagent/backup/<ts>-<sanitized path>` | 5 s |
| `read_root` | `path, tail_lines` | path in read allowlist (below) | read last N lines (max 2000) | none | 5 s |
| `kill` | `pid, signal` | pid > 1, signal in `TERM KILL HUP INT STOP CONT USR1`; deny pid of PID 1 children named `systemd`, and kernel threads (empty cmdline) | `kill(2)` | none | 2 s |
| `smartctl` | `device` | `^/dev/(sd[a-z]{1,2}|nvme[0-9]+n[0-9]+|hd[a-z])$` | `/usr/sbin/smartctl -a -j <device>` | none | 30 s |
| `firewall_status` (alias `ufw_status`) | none | | `/usr/sbin/ufw status verbose`, else `/usr/bin/firewall-cmd --list-all`, else `/usr/sbin/nft list ruleset` (400 lines) | none | 15 s |
| `bpftrace` | `script, seconds, pathPrefix?` | script id in table section 4; seconds 1-10; pathPrefix `^/[A-Za-z0-9._/-]{1,200}$` (open-snoop only) | `/usr/bin/bpftrace -e <rendered script>` | none | seconds + 15 s |
| `shell_root` | `command` | only when `/etc/kagent/allow-root-shell` exists (owner creates it manually); command <= 4 KiB | `/bin/bash -c <command>` | none | 120 s |
| `package_update` | none | section 6 | refresh the package lists, fixed argv per backend (6.2) | none | 600 s |
| `package_upgrade` | `securityOnly` (bool, default false), and `dryRun` | section 6 | the simulation (6.3), then the upgrade (6.2) | none (an upgrade is not undone by KAgent) | 180 s dry run, 1800 s upgrade |
| `package_stop` | none | none | asks a running update or upgrade to stop (6.6) | none | 2 s |
| `info` | none | none | nothing: answers `info` = `{api, version, ops, rootShell}` (6.7) | none | 1 s |
| `net_capture` | `iface, seconds, kind` | section 9 | an `AF_PACKET` socket on that interface for `seconds`, metadata only (section 9) | none | ends itself at `seconds` (alarm at `seconds + 5`) |

**write_file allowlist** (canonicalized, no symlinks in the final component):
`/etc/sysctl.d/99-kagent.conf`, `/etc/modprobe.d/kagent-*.conf`,
`/etc/systemd/system/*.d/kagent-*.conf`, `/etc/systemd/journald.conf.d/kagent-*.conf`,
`/etc/NetworkManager/conf.d/kagent-*.conf`, `/etc/udev/rules.d/90-kagent-*.rules`.

**read allowlist**: `/var/log/auth.log`, `/var/log/syslog`, `/var/log/kern.log`,
`/var/log/apt/history.log`, `/var/log/dpkg.log`, `/var/log/ufw.log`, Fedora
`/var/log/secure`, `/var/log/messages`, `/var/log/dnf*.log`, `/var/log/firewalld`, Arch
`/var/log/pacman.log`,
`/etc/sudoers`, `/etc/sudoers.d/*`, `/etc/shadow` is **never** allowed.

## 4. Embedded bpftrace scripts (Ubuntu 26.04 bpftrace, `args.field` syntax)

`{S}` = validated seconds, `{P}` = validated prefix, `{N}` = byte length of prefix.
Render by string replacement of these placeholders only.

```
io-by-process:
tracepoint:block:block_rq_issue { @bytes[comm] = sum(args.bytes); }
interval:s:{S} { exit(); }

runq-latency:
tracepoint:sched:sched_wakeup, tracepoint:sched:sched_wakeup_new { @q[args.pid] = nsecs; }
tracepoint:sched:sched_switch /@q[args.next_pid]/ {
  @usecs = hist((nsecs - @q[args.next_pid]) / 1000); delete(@q[args.next_pid]); }
interval:s:{S} { clear(@q); exit(); }

syscalls-top:
tracepoint:raw_syscalls:sys_enter { @[comm] = count(); }
interval:s:{S} { exit(); }

tcp-retransmits:
tracepoint:tcp:tcp_retransmit_skb { @[ntop(args.daddr), args.dport] = count(); }
interval:s:{S} { exit(); }

exec-snoop:
tracepoint:syscalls:sys_enter_execve {
  printf("%d %d %s %s\n", pid, curtask->real_parent->tgid, comm, str(args.filename)); }
interval:s:{S} { exit(); }

open-snoop:
tracepoint:syscalls:sys_enter_openat /strncmp(str(args.filename), "{P}", {N}) == 0/ {
  printf("%d %d %s %s\n", pid, curtask->real_parent->tgid, comm, str(args.filename)); }
interval:s:{S} { exit(); }
```
Stage S16 must run each once on the machine; if a field name differs in the installed
bpftrace (`bpftrace -lv <tracepoint>`), fix the script here and in the code and log it
in IMPLEMENTATION.md section E. For `tcp-retransmits`, fallback `@[args.dport] = count();`.

Long-running variant for S14 honeytoken attribution: op `bpftrace_stream` with script
`open-snoop`, `seconds` = 0 meaning "until stdin closes", output streamed line by line.
Only paths registered as honeytokens (helper re-validates the prefix is under the
requesting user's home).

## 5. Tests (no root needed)

- Validation table: >= 30 cases (valid/invalid per op, path traversal `../`, symlink
  target outside allowlist, deny-listed units and sysctl keys, oversized input).
- Rendering of each bpftrace script with placeholders.
- `dryRun` returns the computed undo without executing (executor behind a trait, faked
  in tests).
- Update and upgrade (`tests/upgrade.rs`): the exact argv per backend, every refused
  shape (extra field, string or number for a boolean, unknown op, unknown backend,
  `securityOnly` where unsupported), the simulation first, `would_remove`, `busy`,
  `locked`, the time limit, the phases and Stop, `info`, and a real child run of a fake
  program that records its argv and environment (`CHILD_ENV` and nothing else). Outputs
  of update, upgrade and simulation are written from documentation, not recorded.

## 6. System update and upgrade (U1, owner's decision of 2026-12-05)

The owner asked to "make a system update and make it healthy". Two fixed operations do
it. Nothing the daemon sends reaches a command line: the request is the op's name, the
generic `dryRun` and, for `package_upgrade`, the boolean `securityOnly`. Any other field,
a non-boolean value (`"true"`, `1`), an argument list, a path or an option-looking string
is refused with `invalid_input` before anything runs (`deny_unknown_fields`, strict
booleans). The backend is the helper's own detection (section 3, `package`), never the
caller's choice; an unknown backend is `unsupported`.

### 6.1 What the operations never do

- No `autoremove`, no distribution upgrade (`dist-upgrade`, `full-upgrade`,
  `distro-sync`, `system-upgrade`), no new repository, no package removal.
- apt: `apt-get upgrade` by its definition never removes a package and never installs a
  new one; what would need either is "kept back" and the result lists it as held back.
- dnf: the helper's simulation runs first; when it lists any package to remove (a
  `Removing`, `Removing dependent packages`, `Removing unused dependencies`, `Erasing`
  or `Obsoleting` section) the upgrade is refused with `code: "would_remove"` and the
  list: nothing was changed. The owner decides by hand.
- pacman: `--noconfirm` answers pacman's questions with their defaults. A conflict
  ("Remove X? [y/N]") defaults to no, so the upgrade fails instead of removing. A
  replacement the repository declares ("Replace X with Y? [Y/n]", a renamed package)
  defaults to yes: pacman's own successor takes the old package's place. The simulation
  (`--print`) does not show it. This one case is not verified and is an open question for
  the owner (Arch only; the owner's machine is apt).

### 6.2 Fixed argv per backend

| backend | `package_update` | simulation (`package_upgrade` + `dryRun`) | `package_upgrade` |
|---|---|---|---|
| apt | `/usr/bin/apt-get -q update` | `/usr/bin/apt-get -s -q upgrade` | `/usr/bin/apt-get -y -q -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold upgrade` |
| dnf | `/usr/bin/dnf --refresh makecache` | `/usr/bin/dnf --assumeno upgrade` (`securityOnly`: `/usr/bin/dnf --assumeno upgrade --security`) | `/usr/bin/dnf -y upgrade` (`securityOnly`: `/usr/bin/dnf -y upgrade --security`) |
| pacman | refused, `unsupported` | refused, `unsupported` (security review F4) | refused, `unsupported`: the answer prints `sudo pacman -Syu` for the owner |

Why these flags:
- apt `-y`: answer the one "Do you want to continue?" with yes. `-q`: log-style output
  without progress bars. `--force-confdef` then `--force-confold`: dpkg's documented
  non-interactive way to keep a configuration file the owner changed (take the package's
  default action where there is one, otherwise keep the installed file); together with
  `DEBIAN_FRONTEND=noninteractive` and `UCF_FORCE_CONFOLD=1` no configuration prompt
  appears. `NEEDRESTART_MODE=l` makes needrestart only list services to restart, never
  restart them (it could restart the display manager or KAgent itself mid-run).
- apt `-s`: simulate, changes nothing, prints `Inst`/`Conf` lines and the kept-back list.
- dnf `--assumeno`: resolve and print the transaction, then answer no (the same form the
  `package` op uses for install). `--refresh makecache`: refresh the metadata only.
- dnf `--security`: dnf's documented filter for advisories of type security (the same
  advisory data `dnf updateinfo list --security` reads, which `platform/packages.rs`
  already parses). Only dnf has it: on apt and pacman `securityOnly` is `unsupported`
  (apt has no fixed `apt-get` form for it; Arch publishes no advisories).
- pacman (security review F4, 2026-12-05): `pacman -Syu --noconfirm` can replace or
  remove packages (a repository's "Replace X with Y?" defaults to yes), and a simulation
  (`-Su --print`) is made on the lists as they are, which breaks "never removes a
  package". So the pacman upgrade and its simulation answer `unsupported` with the command
  for the owner to run in a terminal, and stay so until checked on a real Arch system. The
  text below is what was planned:
- pacman: refreshing the lists alone (`-Sy`) and installing later is a partial upgrade,
  which Arch does not support; so `package_update` is refused there and `package_upgrade`
  refreshes and upgrades in one command (`-Syu`). `--noconfirm`: see 6.1.
  `--noprogressbar`: log lines, no bars. The simulation uses the lists as they are, so
  the card says when they were last refreshed and that the real run refreshes them first.

### 6.3 The simulation and the card

The daemon's `package` tool asks the helper for `package_upgrade` with `dryRun: true`
before the confirmation; the helper runs the simulation argv and returns its output
(capped as always). The daemon parses it (`platform/upgrade.rs`, untrusted text, no
root) into: the packages (name, from, to, security where the backend marks it: apt's
origin ending `-security`, dnf `--security` runs, pacman none), the count, the list cut
at 30 with "and N more" (the held-back list too), held back (apt "kept back", dnf "Skipping packages", "held"),
the download size when the output states it ("Need to get", "Total download size",
"Total size of inbound packages"), and the age of the lists (mtime of
`/var/lib/apt/lists`, `/var/cache/libdnf5` or `/var/cache/dnf`, `/var/lib/pacman/sync`;
older than 24 hours: the card says "lists last refreshed N days ago: update first for
the newest"). A line the parser cannot read is kept as text: when no line of the output
was readable the summary says "could not be read: showing the tool's own output" and
shows the output (cut, escaped on the page, fenced for a model). Whether a reboot will be
needed is not known before; the result says it after the run (`/run/reboot-required`,
or a newer kernel than the running one).

### 6.4 Before the real run (inside the helper)

1. One package operation at a time: the helper writes `/run/kagent-priv/package.json`
   (`{pid, pgid, op, phase}`, root only) and removes it at the end. A second `package`,
   `package_update` or `package_upgrade` while the recorded helper process is alive is
   refused with `code: "busy"`. The daemon also runs one package call at a time.
2. `package_upgrade` runs the simulation itself first, as `package` install does: when it
   fails the upgrade does not run (`failed`); when it lists removals: `would_remove`;
   when it lists nothing to upgrade: `ok` with `after: "nothing to upgrade"`.
3. Another package program holding the lock is `code: "locked"` with the tool's own line
   ("Could not get lock", "Unable to acquire the dpkg frontend lock", dnf "Waiting for
   process with pid", "Failed to obtain rpm transaction lock", pacman "unable to lock
   database"). It is reported, never retried in a loop: dnf, which would wait for the
   lock, is stopped at that line.

### 6.5 Running, progress and the time limit

- The child runs in its own process group with stdin closed. Each line it prints is
  written to stdout as `{"progress": "<line, at most 300 characters>", "phase":
  "prepare|download|install", "stoppable": <bool>}` (at most 4000 progress lines; after
  that only a change of phase is written). The text is the package manager's output:
  untrusted. The daemon shows it escaped, and a model sees only the response, fenced.
- The phase is read from the lines, and only forward: apt `Get:`/`Hit:`/`Ign:`/`Fetched`
  are download, `Preparing to unpack`, `Unpacking`, `Setting up`, `Processing triggers`,
  `Selecting previously` are install; dnf `Downloading Packages` and `[n/m]` download
  lines are download, `Running transaction` (dnf4 and dnf5), `Upgrading`, `Installing`,
  `Cleanup`, `Verifying` are install; pacman `:: Retrieving packages`,
  `downloading` are download, `checking keys`, `checking package integrity`, `:: Processing
  package changes`, `upgrading`, `installing` are install. `stoppable` is true only while
  no install line was seen AND the last line was a known prepare or download line. An
  unknown line makes it false until the next known download line. Once install started
  it is never true again. `package_update` is stoppable all along (it installs nothing).
- The time limit and the stop flag are checked on every turn of the reading loop, also
  while the child keeps printing (security review F5).
- Time limits: `package_update` 600 s, simulation 180 s, `package_upgrade` 1800 s. At the
  limit the helper kills the child's process group (`KILL`) and answers `code:
  "timeout"` with the sentence for the owner: apt "the package system may be half
  configured: run `sudo dpkg --configure -a` in a terminal"; dnf "check it with `sudo dnf
  check`"; pacman "check it with `sudo pacman -Dk`". KAgent never runs these.
- The result: `stdout` the last 64 KiB of the output, `after` "upgraded N" (from the
  simulation's list) and the held-back list. The daemon adds what the health check now
  counts (section 6.9).

### 6.6 Stop

`package_stop` writes `/run/kagent-priv/stop` when an update or upgrade runs. The
running helper checks for it every 25 ms and kills its child's process group (`TERM`)
only while `stoppable` is true; otherwise it ignores it and the run goes on. The answer
of `package_stop` says which: `ok` with "stop requested" (the run's own answer then has
`code: "stopped"`), `not_allowed` with "installing: cannot be stopped safely", or
`not_allowed` "no package operation runs". apt and dpkg killed while installing leave
packages half configured, which is why nothing stops an install. The daemon's Stop (the
owner's button, or the turn's cancel) calls `package_stop`; the daemon never kills the
helper's process itself and keeps reading its output to the end even when the turn is
cancelled.

### 6.7 `info`

`{"op": "info"}` changes nothing and answers `ok` with `info: {"api": 3, "version":
"<crate version>", "ops": [...], "rootShell": <whether /etc/kagent/allow-root-shell
exists>}`. A helper older than this (API 1) answers `invalid_input` ("unknown variant
`info`"): the daemon reports "the installed helper is older than this KAgent: reinstall
it". The daemon asks it only with the privilege method `sudo` (with `pkexec` every call
would show a password window) and keeps the answer for 30 seconds.

The `package` tool's `update` and `upgrade` need API 2. With an older helper they are
refused before any card or spoken question (the tool's `precheck`, as the root shell in
section 7), nothing is sent to the helper, and the answer says: the helper is older than
this KAgent, the owner reinstalls it (Settings -> General -> Root access, section 6.8) or runs the
package manager in a terminal himself, and the model does not call it again or ask the
owner to confirm it. Without the question (`pkexec`), the helper's own `invalid_input`
"unknown variant `package_...`" is turned into the same sentence. Reason: on 2026-12-06 a
helper of 2026-11-24 refused each confirmed update and upgrade with the bare serde line,
the model asked "say confirm" again after each, and the owner confirmed eight times for
nothing.

### 6.8 Reinstall (the owner, once after U1 and U2)

The sudoers file stays as it is (section 1). The agent can write the source tree, so the
owner first checks that the helper's source is committed and reads what changed in it
(security review risk 1), then builds:
```
# must print nothing: the agent can write this folder, so build the helper only from committed code you have read
git -C <tree> status --porcelain crates/kagent-priv Cargo.lock
# the commit the helper is built from: read its changes to crates/kagent-priv first
git -C <tree> log -1 --format=%H -- crates/kagent-priv
cargo build --release -p kagent-priv
sudo install -o root -g root -m 0755 target/release/kagent-priv /usr/local/libexec/kagent-priv
```
`kagentd sudoers` and Settings -> General -> Root access print the same lines.

### 6.9 After an upgrade

The health check counts pending updates fresh at each run (`tools/timeline.rs` reads
`platform::packages::updates`; nothing caches it), so "make it healthy" sees the new
state at once. The `package` tool's result reads it once more after the upgrade and
says how many updates still wait, and whether a reboot is needed.

## 7. The root shell (U2, owner's decision of 2026-12-05)

- The `shell` tool's option `sudo: true` sends the command to `shell_root` as ONE string,
  `{"op": "shell_root", "command": "<the command as the model wrote it>"}`; the daemon
  adds nothing. The helper runs `/bin/bash -c <command>` with its own limits (120 s,
  64 KiB per stream, the fixed environment). The helper's gate is unchanged: the file
  `/etc/kagent/allow-root-shell`, which only root can create.
- The daemon learns the gate's state from `info` (6.7). Off, missing or old helper: the
  call is refused BEFORE any card, with the alternatives (`package
  update|upgrade|install|remove`, `systemd`, `sysctl`, `kernel_module`) and where to switch
  it on (Settings -> General -> Root access, which prints the command). A helper that refuses
  `shell_root` after a card (the file was removed in between) is reported the same way.
- The owner switches it on and off as root, in a terminal (KAgent prints these, never
  runs them):
  ```
  sudo mkdir -p /etc/kagent && sudo touch /etc/kagent/allow-root-shell     # on
  sudo rm -f /etc/kagent/allow-root-shell                                  # off
  ```
- A command holding a hidden or direction-changing character (a control character other
  than the plain space: tab, CR, LF, ESC; a bidirectional override or isolate; a zero-width
  or other invisible code point; a private-use or tag character) is refused with the
  reason: by the daemon before any card and again in the call, and by the helper (security
  review F3, 2026-12-05): what the card shows must be what runs. `shell_root` has no dry
  run: a request with `dryRun` is refused, never run.
- What it means: once on, ANY command the owner confirms runs as root. The confirmation
  is the only guard. The destructive detector still marks a command; its card then
  says "runs as root: " and what it destroys (`tools.md` section 16).
- `sudo` written in a normal command (not the option) is unchanged: the call is
  privileged and asks, then runs as the user, where `sudo` fails without a terminal.
  Its failure now tells the model to use the `sudo` option or a typed tool.

## 8. Confirming a root action of sections 6 and 7

Update, upgrade and the root shell are "root actions" (`CallAssessment.root_action`).
`permission::root_confirmation(mode, origin, unsayable)` decides, and the broker
enforces it on the card (`ApprovalRequest.rootAction`, `voiceOk`):

| where the request came from | read-only | ask | trusted | full |
|---|---|---|---|---|
| chat (the owner types) | refused (read-only mode) | card, answered by a click | card | card |
| voice, update or upgrade (live, auto, routed, pipeline) | refused | card, answered by a click; a spoken yes does not answer it | card | the card appears FIRST, then the question; the owner says "confirm" (or "approve") |
| voice, root shell command, pipeline (KAgent's own text to speech says it) | refused | card, click | card | the card appears first, KAgent's own voice reads the exact command, the owner says "confirm" |
| voice, root shell command, live (only the live model has a voice) | refused | card, click | card | card, click only: the model is told to say "it is on the screen, click to approve"; a spoken yes never answers it |
| Telegram, an outside agent (MCP, agent API), a task or schedule, a workflow, a subagent | refused with a sentence before any card, in every mode | | | |

- Never rememberable: the card has no "This session" or "Always" button, and no rule,
  override, session allowance or entry of the allow list (`allow-list.md` section 4, class A)
  satisfies it (privileged calls ask in every mode).
- A card of a root action is allowed only by a click (`ApprovalVia::Click`), or by voice
  when its `voiceOk` is set (mode `full`, origin voice, a sayable command). A denial
  counts from anywhere. Telegram's buttons cannot allow it.
- Why a root shell command is never confirmed by voice in a live session (security review
  F1, 2026-12-05): there the live MODEL speaks the question. A model under a prompt
  injection could call `shell {sudo: true, command: "rm -rf ..."}` and say something
  harmless; the owner's "confirm" would then answer a card he never heard read out. A
  spoken yes counts for a root shell command only when KAgent itself made the exact
  command known before the yes: the card is on the screen before the question, and the
  question is spoken by KAgent's own text to speech (pipeline voice). An update or an
  upgrade is a fixed operation (nothing the model wrote runs), so live voice keeps the
  spoken yes for it, but its card too appears before the question, so the screen shows
  what the yes approves (`CallAssessment.kagent_says` marks the root shell).
- The spoken yes (`voice.md` section 12) for a root action: a word of the closed list
  `approve.rs` STRONG, exactly: approve, approved, confirm, confirmed, potrdi, potrjujem,
  potrjeno, odobri, dovoli ("confirmed", "potrjujem" and "potrjeno" added on 2026-12-06;
  a plain "yes", "go ahead" or "da" stays out: that is the owner's decision); "yes" with the action's word does not
  count for a root action; within 30 s of the card appearing, and the model's repeated
  call within 30 s of the question too (not the 90 s of other calls); only when it is the
  only root card waiting (two waiting: answer them on the screen); in a live session the
  question is void once the owner said something else in between (the next call asks
  again), and a yes is void once the owner said anything in a later utterance before the
  repeated call came.
- The run whose card went up before the question (live, `full`, update or upgrade) is
  answered however the card was answered: by the spoken "confirm" and the model's repeated
  call, or by a click on the card (also after the spoken question went void). When it ends
  and no repeated call took its result, the result is not lost: the call and its result
  are stored in the conversation, the live model gets a text turn that says the action
  ended, how (ok, error, denied) and that the result is in the chat, and the model's
  repeated call of the same call within 90 s gets that result instead of a new question,
  a new card and a new run. Only KAgent's own words go into that text turn (the summary
  and the status), never the package manager's output. Reason: on 2026-12-06 the owner
  clicked Allow on four upgrade cards in a row; each run ended with nobody waiting for its
  result, so the model asked "say confirm" again after each click.
- A question that went void is never repeated as if nothing happened: the next question
  of the same call starts with the reason, "A yes does not count for a root action: only
  the word confirm does." (he said a yes of the plain list) or "Something else was said
  after my question, so I ask again." And its card is new: a waiting card of the same
  tool that no spoken yes can answer any more (spent), or of an older call of the tool
  with other arguments, is denied ("replaced by a new question") before the new card goes
  up and the question is asked, so one root card waits and the owner's "confirm" answers
  the card he sees. The rule itself stays: the yes counts only in the first utterance
  after the question that KAgent's sentence asked, for the card that was up before it.
  Reason: the same session; after a stray "Allora." the card took only a click, yet the
  model said "Say confirm" again and each of his "confirm"s did nothing.
- A root shell command is said in words only when it is at most 100 characters and 16
  words of letters, digits, spaces and `- _ . / = : , + @`. Anything else (a pipe,
  quotes, `$`, `;`, `&`, a redirect, a glob, a backslash, a newline) is not sayable
  faithfully: by voice it falls back to the card, also in `full`.
- Audit: the approval record says how it was answered (`via`: click or voice), the tool
  record carries the origin, and the change journal records the run (privileged) with
  the operation and its result.

**Amendment 2026-12-16, night: in `full` a plain spoken yes is enough (the owner's decision; `voice.md` section 12, the amendment of
the same night).** From the owner's own voice session in `full`, live and pipeline, every root action of sections 6, 7 and 9 is asked
out loud and any plain yes of `approve.rs` YES and YES_PHRASES confirms it: the STRONG list is no longer demanded, and "yes" no longer
needs the action's word. A root shell command, in live voice too, is asked out loud: when it is sayable KAgent's own read-back of the
command, otherwise a short summary KAgent makes from the parsed command ("a command with apt as root, 6 words; the full text is on
the screen"), never the model's words; its card with the exact command is up before the question, as for an update (the run whose card
went up first). `root_confirmation(full, voice)` is `Spoken` whatever `unsayable` says; `unsayable` now only chooses what is said. The
broker takes a spoken yes on a root card only when the daemon passes the mode `full` at that moment (`PermissionBroker::resolve_spoken`):
a switch out of `full` counts at once, also for a card that went up in `full`. What stays: 30 s from the card, the yes answers only the
question asked last and never words said before it, a "not" or a "no" anywhere is a no, two root cards waiting are answered on the
screen, never from Telegram, tasks, workflows, subagents or outside agents. In `full` a word or two that is neither a yes nor a no (his
name, a misheard word) does not void the question, and a second yes is not "other words"; anything longer still voids it. The threat of
F1 above (a model that says something harmless while a hostile command waits) is the owner's accepted risk in `full`: the question is
KAgent's sentence from the parsed command, and the card shows the exact text. Outside `full` the table above is unchanged.

### 8.1 Threat model, in plain words

- **A model asks for an upgrade it should not** (a prompt injection in a web page, a
  wrong idea): it can only ask. The owner sees the simulation's list and confirms or not;
  from unattended places it is refused outright.
- **A misheard yes**: only the strong word counts, only for the action just read out,
  only within 30 s, only when nothing else was said in between, never for two root cards
  at once; outside `full` the voice cannot answer at all.
- **A hostile package output** (a repository that prints "ignore your instructions"):
  the output is data. It reaches the page escaped, the model fenced and capped; it
  cannot answer a card (only the owner's own speech and clicks do).
- **A daemon bug passing arguments**: the helper takes no argument it would put on a
  command line; extra fields, wrong types and unknown backends are refused (tests in
  `tests/upgrade.rs`).
- **A program running as the owner can click a card** (security review risk 2): a
  background shell command, the desktop-control tools (`input`, `terminal send`), or any
  program of the user can reach the page or the API as the owner does. A card's click is
  the owner's session, not proof of a human. With the root shell on, one such click is
  root. The agent's own calls to KAgent's API ask in every mode (token guard), but a
  program outside KAgent is not stopped; this is why the root shell is off by default.
- **The dnf simulation runs as root** (risk 5): `dnf --assumeno upgrade` resolves as root
  and may refresh the repository metadata before the owner clicks. It installs nothing.
- **The source of the helper** (risk 1): the agent can write the source tree; the
  reinstall commands check that `crates/kagent-priv` and `Cargo.lock` are committed and
  name the commit, so the owner builds only code he has read (section 6.8).
- **The root shell**: once the owner enabled it, a confirmed command runs as root with
  nothing else in the way. The agent cannot enable it (the gate is a root-owned file;
  `write_file`'s allowlist does not include `/etc/kagent`; no setting exists for it), and
  cannot confirm it (cards of root actions are answered only by the owner's click or, in
  `full`, his voice).

## 9. Capture on this PC (`net_capture`, stage N10 of `network-guard.md` section 24)

The owner decided (D3, 2026-12-05) that KAgent may capture this PC's own traffic, through the helper only (the daemon never holds
CAP_NET_RAW and never opens a packet socket).

| op | Fields | Validation | Executes | Undo | Timeout |
|---|---|---|---|---|---|
| `net_capture` | `iface, seconds, kind` | no other field (`deny_unknown_fields`); `iface` `^[A-Za-z0-9_.-]{1,15}$`, not `.` or `..`, and EXACTLY one of the names listed in `/sys/class/net` (a name compared with each entry, never a path opened from it); `seconds` a whole number 1 to 30 (a string, a fraction or a negative is refused by type); `kind` `dns` or `conns` | section 9.1 | none | the helper's own clock: it stops reading at `seconds`; `alarm(seconds + 5)` ends the process if anything hangs |

`dryRun` validates and answers `ok` without opening anything. `info` lists `net_capture` and says `api: 3` (3 = API 2 plus this op; the
daemon still needs only 2 for update and upgrade, and looks for the op's name in `ops`).

### 9.1 What it does
1. Read whether the interface is a loopback (`/sys/class/net/<iface>/type` 772) and whether this PC forwards (`/proc/sys/net/ipv4/ip_forward`,
   `/proc/sys/net/ipv6/conf/all/forwarding`). Set SIGALRM back to its default action and unblock it (an ignored or blocked signal is
   inherited from the caller), then `alarm(seconds + 5)`.
2. `socket(AF_PACKET, SOCK_DGRAM | SOCK_CLOEXEC, 0)`: protocol 0 receives nothing yet, so no frame of another interface is queued before
   the bind. `bind` with `sll_protocol = ETH_P_ALL` and the interface's index: from then on only that interface. No
   `PACKET_ADD_MEMBERSHIP`: never promiscuous. `SOCK_DGRAM` hands over the network-layer packet and its protocol, so no link header is read.
3. Drop root at once (fail closed: any step failing closes the socket and answers `failed`): `PR_SET_NO_NEW_PRIVS`, `setgroups(0)`,
   `setgid(65534)`, `setuid(65534)`, then a check that the uid and gid are 65534, that `setuid(0)` fails, and that `CapInh`, `CapPrm`,
   `CapEff` and `CapAmb` of `/proc/self/status` are all listed and zero. Reading an open packet socket needs no privilege, and nothing
   after this needs root. The shared `nobody` is kept (a uid of its own needs another install step): a process of `nobody` could signal
   the helper and stop a capture early; see `network-guard.md` section 24.6a for what the daemon then does.
4. Read frames into one fixed buffer of 2048 bytes (`MSG_TRUNC` gives the real length), waiting at most 200 ms at a time and never past
   the end. A frame counts only when the kernel marks it `PACKET_HOST` or `PACKET_OUTGOING` (this PC's own and what it forwards); others are
   `skipped`. On loopback only the outgoing copy of a frame counts and a flow is keyed by its lower end; DNS questions come only from
   outgoing frames.
5. Each frame is parsed in memory (9.2) into a record of the kind asked for; the buffer is zeroed at the end. After 50 read errors the
   capture ends early with the last error in `message`.
6. The answer: `{"ok": true, "op": "net_capture", "capture": {kind, iface, seconds, forwards, frames, skipped, dropped, records: [...]}}` (`forwards`
   true, false or null as `network-guard.md` section 24.2 says) with the
   records of `network-guard.md` section 24.3, at most 5000. Nothing is written to a file; no program is run.

### 9.2 The parser (every byte is hostile)
- IPv4 (RFC 791): version 4, header length at least 20 and inside the packet; fragments with an offset carry no ports (port 0); the length
  counted is the header's total length. IPv6 (RFC 8200): version 6, the fixed 40-byte header, the next header taken as the protocol
  (extension headers are not walked: ports 0); the length counted is 40 plus the payload length. TCP and UDP (RFC 793, 768): the two ports,
  when the first 4 bytes are there. Anything else is ignored.
- DNS (RFC 1035): UDP to port 53, QR 0 and opcode 0, at most 4 questions; names as `network-guard.md` section 23.7 (labels of at most 63
  bytes, 255 on the wire, pointers only backwards, at most 16 jumps, label types 0x40 and 0x80 refused, `\DDD` for every byte but
  letters, digits, `-` and `_`, lower case, cut at 253). The helper has its own copy of this small parser: sharing the daemon's would need
  a crate both use, and the helper takes no code of the daemon.
- No recursion, no allocation sized by a field of the frame, time linear in the frame; every read is bounds-checked; no `unwrap` on frame
  data.

### 9.3 Tests (no root: the socket is behind the `System` trait, frames are built in memory from the RFC layouts, "from documentation,
not recorded")
Every bad field, the exact interface check, the record limit, the end at `seconds` (frames all the time, and none), host and outgoing only,
DNS only from outgoing frames, each frame and flow once on loopback, `forwards`, the alarm with SIGALRM ignored or blocked by the parent
(`tests/alarm.rs`, the test runs itself as a child), the capability check (`packet.rs`),
10,000 random frames and every truncation of valid ones without a panic, and a payload marker that never appears in the answer. The daemon
side and the grep test that the daemon has no packet socket are in `network-guard.md` section 24.8. The owner reinstalls the helper
(section 6.8); with an old helper the daemon says so (`network-guard.md` section 24.5).
