# Spec: watchers, alerts, intrusion detection, traffic rules

## 1. Alert model

```json
{"id": "alr_20261123_100000_ab12", "ts": "...", "lastSeen": "...", "count": 3,
 "rule": "ssh-bruteforce", "severity": "info|review|high",
 "status": "open|acked|resolved",
 "title": "12 failed SSH logins from 203.0.113.9 in 5 min",
 "cause": "repeated password failures for invalid users",
 "evidence": [{"kind": "log|process|file|flow|router", "text": "...", "data": {}}],
 "proposal": "block 203.0.113.9 on the router for 1 day (router_block_ip)",
 "dedupeKey": "ssh-bruteforce:203.0.113.9",
 "note": "...", "ackedBy": {"by": "owner|telegram|agent", "sessionId": "...", "at": "..."}}
```
- `note` and `ackedBy` are there once the alert was acknowledged. `agent`: KAgent did it, asked in the conversation `sessionId`.
- Same `dedupeKey` within the rule's cooldown -> increment `count`, update `lastSeen`,
  emit `alertUpdated` (no new notification unless severity rises or the alert opens again, section 1.2).
- `proposal` text: rules give a static template; for `review`/`high` the daemon may
  replace it with a fast-model suggestion (single call, evidence only, 15 s timeout,
  static template on failure). The model never acts from a watcher; actions happen
  only in a session the owner starts (`/alerts/:id/investigate`).
- That session (origin `alert`) starts with one message, the starting task
  (`watch/investigate.rs`): it begins with `[Starting task of this alert session]`, holds
  the alert, and ends by saying that a later request of the owner wins. The system
  prompt has the matching rule: the owner's newest message replaces an earlier task,
  also the starting task; the agent goes back to the alert only when asked (v0.0.2).
- Notification: desktop notification for `review` (normal urgency) and `high`
  (critical urgency); `info` only in the UI. Quiet hours suppress `info`/`review`
  notifications (stored, shown later), never `high`. Spoken only if
  `watchers.spoken` and a live session is active: since N5 of the network guard (G6) a `review` or `high` alert is said as one fixed
  `[SAY]` sentence with its title quoted (`Alert: "<title>". It is in Alerts.`) in an open `live` or `auto` session, at a pause, at most
  3 in 10 minutes and then "and N more", quiet hours holding `review` (`network-guard.md` section 13.3). The network rules (`guard-`,
  `flow-`, `router-`, `lan-`) follow `netguard.spoken` instead.
- Every raised alert is written to the audit log (`kind: alert`).

### 1.1 Acknowledging through the agent (`ack_alerts`, v0.0.3; security work)

The alerts are how the owner learns of an intruder, so neither an intruder nor text in an alert may use KAgent to hide them. The tool
is `watch/ack.rs`; its schema and output are in `tools.md` section 10.

1. **It only acknowledges.** No alert is deleted or resolved. An acknowledged alert stays in the list, with `ackedBy` and the note.
2. **Alerts that always ask**: severity `high`, and every alert whose rule is not on the short list of machine health rules (`oom-kill`,
   `disk-space`, `thermal`, `throttling`, `dkms-broken`, `security-updates`). So honeytokens, persistence, SSH, sudo, AppArmor, kernel
   modules, the network and the router always ask at any severity, and so does a rule nobody classified yet. A failed unit, a segfault
   and a kernel warning ask too: a protection that was stopped and an exploit that crashed its target look like that. One such alert in the selection makes the whole call ask: every time, in every mode, `full` included,
   before any override, Always rule, session allowance or allow list, and its card offers neither Always nor This session.
3. **Only where the owner is.** Refused when the call runs, before any card: from a task or schedule, a workflow, a subagent or
   worker, an outside agent (agent API, MCP), a call a hook rewrote in one of those places, and in every turn the owner's own message did not
   start. The owner's own are a message typed in the window, a request by voice and a message in their Telegram chat; the code that
   receives one marks it (`TurnOpts.by_owner`), and a turn without the mark is refused, so a new way to start a turn is refused until
   someone decides otherwise. A turn he typed that then took in a message he did not type at the machine (Telegram, a paired
   phone, voice, a comment on a diff; `secret-request.md` section 9) is refused from then on too. Without it are: the starting task of `/alerts/:id/investigate`, the screen watch, a subagent's or
   workflow's report, a page captured with the browser extension, comments on a diff, and KRunner (any program of the session can call
   it). A turn tried again is what it was (`lastTurn.byOwner`, `api.md` section 21). A message the owner writes
   while such a turn runs does not lift it: the refusal says to ask again in the next message, which starts a turn of the owner.
   Hooks of `AlertRaised` run programs and reach KAgent only as an outside agent.
4. **The card is the daemon's.** Counts and titles come from the stored alerts, never from the model. Titles are text of other programs:
   each is cleaned to one line, cut and quoted (`net/guard/clean.rs`), and shown as text. A title can match the owner's `text` filter
   and nothing more, which is why the card lists every alert.
5. **What was shown is what is acknowledged.** The ids are kept when the card is made. Left out, and said in the answer: an alert that
   came later (not in the set), one that is no longer open, one whose severity rose since, and one that always asks and
   happened again since. A call with no kept set is refused.
6. **Channels.** Voice: the card goes up first and is what the answer counts for, whatever the severity; outside `full` only a
   click answers it; in `full` also any plain yes the owner says after the question ("yes", "sure", "go ahead", "potrdi"), whole, with no
   "not", "but" or question in it (`live/confirm.rs`, `live/full_yes.rs`): no special word is needed. The daemon counts only words of the
   owner's own speech, for the alerts on that card. A request by voice is always the owner's own (rule 3). Telegram:
   a message there shows only a summary, not the list, so a selection with an alert that always asks is refused there and its card is
   never forwarded (`bots.md` section 4); the owner does it in the app. Other alerts follow the normal rules there.
7. **Audit.** One record of kind `alert` with `action: acknowledged`, who, the conversation, the call and each alert's id, rule, severity
   and title, written before the alerts change: when it cannot be written nothing is acknowledged. The owner's own Acknowledge (the
   window, Telegram) writes the same record.
8. **From a Paired phone** the route `POST /api/alerts/:id/ack` answers 403 `step_up_required` for an alert that always asks (rule 2), until the request
   is signed (`remote.md` section 9.2 B); other alerts are acknowledged as at the window.

The Alerts view has **Acknowledge all shown**: a dialog names the count and lists by title every alert that always asks (`asks` of
`GET /api/alerts`), the `high` ones first, and counts the others by rule. Only the alerts that were in the list when it opened are
acknowledged: `POST /api/alerts/:id/ack` for each, with the `severity` and `count` that were shown. One that changed since (rule 5) is
not acknowledged: the route answers 409, the dialog goes on with the others, reads the list again and shows the changed ones as they
are now, to be acknowledged or left.

### 1.2 An acknowledged alert opens again

Acknowledging covers what the owner saw, not what comes after it. When an acknowledged alert's key is hit again within its cooldown:

- **its severity rose**, or it is one that **always asks** (section 1.1, rule 2) and something new happened: the same alert is `open`
  again, without its note and `ackedBy`, with the text of the new hit, and it is notified like a new one. Later hits only count, until
  the owner acknowledges it again.
- **a health rule at the same severity**: it stays acknowledged; `count` and `lastSeen` go on.

Some checks read the same thing on every pass and find the same trouble until it is gone: the persistence watch (against its baseline,
every 10 minutes), the disk check, `guard-containment-missing` and `guard-sniffer-stuck`. They give what they read (`hit_standing`,
kept as `state`): the persistence watch the hash of the content, the others nothing more than that it is still so. The same state again
is no new occurrence: it does not add to `count` and opens nothing. So an acknowledged unit file stays quiet as it is, and another edit of
it opens its alert again. After the cooldown a hit raises a new alert, as before.

## 2. Watcher framework (S13)

```rust
#[async_trait] pub trait Watcher: Send + Sync {
    fn name(&self) -> &'static str;
    async fn run(&self, tx: mpsc::Sender<AlertDraft>, cancel: CancellationToken) -> anyhow::Result<()>;
}
```
Manager restarts a crashed watcher with backoff (5 s, 30 s, 5 min) and raises `info`
`watcher-failed` after 3 crashes. Matchers are pure functions `fn(&JournalEntry) ->
Option<AlertDraft>` so they are unit-testable with JSON fixtures.

Journal source: one `journalctl -f -o json --since now` child; parse `MESSAGE`,
`_SYSTEMD_UNIT`, `SYSLOG_IDENTIFIER`, `PRIORITY`, `_PID`, `_COMM`, `__REALTIME_TIMESTAMP`.
Kernel lines have `_TRANSPORT=kernel`.

## 3. System rules (S13)

| rule | Source / match | Threshold | Severity | Cooldown | dedupeKey |
|---|---|---|---|---|---|
| `oom-kill` | kernel: `Out of memory: Killed process (\d+) \((.+?)\)` or `oom-kill:` | each | review | 1 h | `oom:<comm>` |
| `kernel-warning` | kernel: `^(WARNING:|BUG:|kernel BUG|general protection fault|Oops)` | each | review | 6 h | `kwarn:<first 60 chars>` |
| `segfault` | kernel: `(\S+)\[(\d+)\]: segfault at` | 3 in 10 min same comm | info | 6 h | `segv:<comm>` |
| `unit-failed` | poll `systemctl --failed --output=json` 60 s (+ `--user`) | new failed unit | review | 6 h | `unit:<scope>:<unit>` |
| `disk-space` | statvfs on mounts from `/proc/mounts` (ext4, btrfs, xfs, vfat >1 GiB) every 5 min | >= 90% review, >= 97% high | review/high | 12 h | `disk:<mount>` |
| `thermal` | `sensors -j` every 30 s: any temp >= its `high` (or 90 C if absent) for 2 consecutive min; GPU `nvidia-smi` temp >= 85 C | sustained | review | 1 h | `thermal:<sensor>` |
| `throttling` | `nvidia-smi` `clocks_throttle_reasons.active` thermal bits, or kernel `cpu clock throttled` | sustained 2 min | info | 6 h | `throttle:<device>` |
| `dkms-broken` | on daemon start and when `uname -r` changed since last run: `dkms status` lines not `installed` for the running kernel, or NVIDIA module not loaded while the card is present | each | high | 24 h | `dkms:<kernel>` |
| `smart` | daily priv `smartctl` per disk: health not PASSED, media errors > 0, reallocated > 0, percentage used >= 90 | change vs last | high | 24 h | `smart:<dev>:<attr>` |
| `security-updates` | daily `apt list --upgradable` lines containing `-security` | count > 0 | info | 24 h | `secupd` |
| `apparmor-denied` | kernel/audit: `apparmor="DENIED"` | 5 in 10 min same profile | info | 6 h | `aa:<profile>` |
| `ssh-bruteforce` | unit ssh/sshd: `Failed password for (invalid user )?(\S+) from (\S+)` or `Invalid user (\S+) from (\S+)` | >= 10 per source IP in 5 min | review (high if the IP is external and sshd listens on a non-LAN address) | 1 h | `ssh-bf:<ip>` |
| `ssh-login` | `Accepted (password|publickey) for (\S+) from (\S+)` | each, when webcam/idle says owner away or between quiet hours | review | none | `ssh-in:<ip>:<user>` |
| `sudo-new` | `/etc/group` sudo members changed (inotify) | each | high | none | `sudoers-group` |

## 4. Intrusion detection on the PC (S14)

| rule | Mechanism | Severity | Evidence |
|---|---|---|---|
| `honeytoken-access` | inotify `IN_OPEN | IN_ACCESS` on registered honeytokens; ignore events while KAgent itself reads them (internal flag) | high | path, time; with S14b bpftrace stream: pid, ppid, comm, exe (`/proc/<pid>/exe`), cmdline, user, process tree (walk ppid) |
| `honeytoken-modified` | `IN_MODIFY | IN_DELETE_SELF | IN_MOVE_SELF | IN_ATTRIB` | high | same + new hash |
| `persist-authorized-keys` | baseline diff of `~/.ssh/authorized_keys` (and `/root/.ssh/authorized_keys` via `read_root` if allowed) | high | added key fingerprints (`ssh-keygen -lf`) |
| `persist-unit` | new unit/timer file in `~/.config/systemd/user/`, `/etc/systemd/system/`, `/etc/systemd/user/`; inotify + 10 min diff | review (high if ExecStart points into `/tmp`, `/dev/shm`, `~/.cache`, or a hidden dir) | unit file content (first 40 lines) |
| `persist-cron` | crontab hash change (`crontab -l`), `/etc/cron.*` new files | review | diff |
| `persist-suid` | hourly (not in the first round after a start, unless there is no baseline yet) `nice -n 19 ionice -c 3 find /usr /opt /home -xdev -user root -perm -4000 -type f` vs baseline | high for new file | path, owner, mtime, sha256, `dpkg -S` owner package (none = suspicious) |
| `persist-preload` | `/etc/ld.so.preload` exists or changed; `LD_PRELOAD` in `/proc/*/environ` of user processes (hourly sample) | high | content |
| `module-new` | `/proc/modules` set vs baseline + kernel log `module verification failed` / taint bits O, E newly set | review (high if unsigned and not from dkms) | name, `modinfo` filename/signer |
| `sudoers-change` | `/etc/sudoers.d/*`, `/etc/pam.d/*` hash change (`read_root` allowed for sudoers.d) | high | file, diff when readable |
| `exec-suspicious` (S16, opt-in) | exec-snoop stream: shell (`sh, bash, dash, zsh, python* -c, perl -e, nc, ncat, socat`) whose parent comm is a service daemon or browser (`firefox, chrome, chromium, thunderbird, java, node` under a service, `apache2, nginx, php-fpm`), or exe path under `/tmp`, `/dev/shm`, `/run/user/*/` | high | process tree |
| `reverse-shell` (S16, opt-in) | every 30 s for interactive shells: fd 0/1 of the process is a socket (`readlink /proc/<pid>/fd/0` = `socket:[...]`) with a remote peer in `ss -tpn` | high | pid, peer address, tree |
| `listener-new` | `ss -tulpnH` every 5 min vs set seen in the last 7 days | review | port, process, exe |
| `agent-silent` | user timer `kagent-heartbeat.timer` (every 2 min) checks `<data>/heartbeat` mtime < 5 min, else `notify-send -u critical "KAgent stopped"` | high | n/a (handled outside the daemon) |

Baseline rules: first run takes the baseline silently (`info` "baseline taken").
Changes made by KAgent's own change journal are added to the baseline automatically
(matched by path + time window of the change), everything else alerts.

Honeytokens (opt-in, created by `POST /api/sentinel/honeytokens`):
- `~/.aws/credentials.legacy`: `[backup]` profile, fake `AKIA` id with the marker in
  the secret.
- `~/.ssh/id_backup` + `.pub`: a real ed25519 keypair generated for this purpose, never
  added to any authorized_keys.
- `~/Documents/passwords-old.kdbx`: 64 KiB random bytes with a KeePass header magic.
- `~/.config/backup.env`: fake `OPENAI_API_KEY=sk-...marker`, `DB_PASSWORD=...`.
- Print the instruction to exclude these from Baloo indexing
  (`balooctl config add excludeFolders` / file list) so the indexer does not trigger them;
  also ignore events from `baloo_file` if pid attribution is active.

## 5. Network and router rules (S15)

| rule | Source | Threshold | Severity | Cooldown | dedupeKey |
|---|---|---|---|---|---|
| `lan-new-device` | DHCP leases + ARP every 2 min; MAC not in `devices` | each | review | none | `newdev:<mac>` |
| `router-scanner` | address list `scanners` new entries (poll 2 min) | each | info (review if source is inside the LAN) | 24 h | `scan:<ip>` |
| `router-login-failed` | `/log` topics `system,error,critical` `login failure for user (\S+) from (\S+)` | >= 3 in 10 min | review | 1 h | `rtr-login:<ip>` |
| `router-trap-account` | login (success or failure) of the decoy router user `admin2` (created by owner per setup) | each | high | none | `rtr-trap:<ip>` |
| `flow-new-destination` | a LAN device talks to a destination /24 never seen for that device, between 01:00-06:00 local, > 1 MiB | each | info | 24 h | `newdst:<src>:<dst/24>` |
| `flow-volume-spike` | device bytes in a 5 min bucket > 10x its 7-day median for that hour and > 200 MiB | each | review | 6 h | `spike:<src>` |
| `flow-port-fanout` | one LAN source to >= 50 distinct dst ports or >= 30 distinct LAN hosts in 5 min | each | high | 1 h | `fanout:<src>` |
| `flow-honeypot-touch` | any flow to the OpenCanary host IP (settings) from the LAN | each | high | 1 h | `canary:<src>` |
| `router-unreachable` | REST fails 5 times in a row (10 min) | each | info | 6 h | `rtr-down` |

Containment is never automatic. Proposals reference `router_block_ip` (external IPs)
or "move device to quarantine VLAN" (owner action, documented, not automated in S15).

### 5.1 The network guard's rules (v0.0.3, `network-guard.md` section 10; stage N2)

| rule | Source | Severity | Cooldown | dedupeKey |
|---|---|---|---|---|
| `guard-mining-port` | a flow or connection from a LAN device to a public address on a port of `netguard.detection.miningPorts` | review (high when a pool name matches too) | 6 h | `mine:<dev>` |
| `guard-pool-dns` | a remote address the device talks to has a router DNS cache name whose whole labels match the pool list | high | 6 h | `pool:<dev>:<name>` |
| `guard-upload-new-dest` | more than `uploadMiB` (100) in 5 min to a /24 first seen in the last 24 h | review | 6 h | `up:<dev>:<net>` |
| `guard-block-leak` | traffic still seen to or from an address with an active KAgent block | review | 1 h | `leak:<addr>` |
| `guard-containment-missing` | blocking on but an owner-pasted `kagent:` raw or filter rule is missing or disabled | high | 24 h | `cont-missing` |

- The trusted list is checked first. Flow rules only alert, never act (UDP flows can be spoofed from the LAN).
- Proposals name the owner's buttons ("Block 1 h", "Quarantine 1 h").
- Since N1 the router text in the alerts above (`lan-new-device` host names, the log lines in `router-*` evidence) is cleaned as
  `network-guard.md` section 7 says; the alert session's starting task and `list_alerts` fence alert text (review fix D, 2026-12-06).

## 6. Tests

- Each matcher: 1 positive + 1 negative fixture (journal JSON lines, `sensors -j`
  output, `ss` output, REST JSON, IPFIX bytes).
- Dedupe/cooldown with a fake clock.
- Baseline diff: added/removed/changed items, own-change suppression.


## Footprint changes to the watchers (v0.0.3, `footprint.md` section 4)

- **Start order**: the journal stream and the honeytokens start at once; the periodic watcher after 45 s, the persistence watch after 90 s, and no walk of the file
  system before 5 minutes (`startup_order.rs`).
- **Setuid scan**: `/usr` and `/opt` are walked after a package operation (the package database or `/usr/local/bin`, `/usr/local/sbin`, `/opt` changed) or a boot,
  and never twice an hour; `/home` once a day; the diff reports only what a walk saw, the other items are carried over from the baseline. The state is
  `<data>/sentinel/scan-state.json`. Still `nice -n 19 ionice -c 3 find ... -xdev`.
- **Periodic watcher** (round 30 s, 4x while idle, `idle.rs`): temperatures from `/sys/class/hwmon` every round (the same rule: 4 readings at or over the limit);
  the GPU every 2 minutes, only while the card is awake, 2 readings at 85 C or more; failed units every minute over D-Bus (`systemctl --failed` only when the bus
  does not answer); disks every 5 minutes with `df -B1 --output=...` (the old `df -P --output=` was refused by `df`, so the `disk-space` rule never fired:
  fixed); the daily update check 150 s after the watcher starts, then daily.
- The labels of a temperature are `<hwmon name>/<label>` (`k10temp/Tctl`), not `sensors`' `k10temp-pci-00c3/Tctl`: the alert key of an old hit changes once.

## 7. Attack signs from a server's logs (S6; security work)

`security-checks.md` section 19 says what is read and how. These rules are judged in the daemon over parsed fields only; an alert holds the
server's label, a source address, counts, times, status numbers, path class names and ATT&CK ids, never text of a log. Every alert has an
empty `proposal`: nothing is blocked or changed. Dedupe key `signs:<rule>:<target>:<source>`, cooldown 1 hour. None of them is a machine
health rule, so acknowledging one through the agent asks every time (section 1.1).

| rule | sign | severity | window | threshold |
|---|---|---|---|---|
| `srv-probe-burst` | one source asks for sensitive paths or gets 404 | review | 5 min | 30 requests |
| `srv-login-spray` | one source fails for many accounts (high), or one account from many sources (review) | high, review | 10 min | 8 |
| `srv-login-after-failures` | a login after many failures from the same source | high | 10 min | 10 failures |
| `srv-object-walk` | numbered paths walked, mostly refused or missing | high | 5 min | 20 paths |
| `srv-multi-stage` | probing and two of looking, listing, refused logins from one source | high | 10 min | 3 of 4 stages |
| `srv-persists-after-refusal` | goes on after being refused | review | 10 min | 20 refusals, then 20 more requests |
| `srv-decoy-touch` | a decoy path of the server is asked for (`security-checks.md` section 19.8); never cut by the 5 alerts of a pass | high | 10 min | 1 request |
| `srv-signs-more` | further sources past the 5 alerts of one pass of one server, counted | review | - | 5 alerts |
| `srv-signs-unread` | the logs of a server could not be read 3 times in a row | info | - | 3 passes |

An IPv6 source is its /64. The half of `srv-login-spray` about one account has the dedupe key `signs:srv-login-spray:<target>:spread-<n>`,
`n` a number held in memory for that account (never its name or hash). `srv-signs-more` has `signs-more:<target>`. Behind a proxy
`srv-decoy-touch` has no source and the key `signs:srv-decoy-touch:<target>:proxy`; the addresses past 20 of one pass are one alert with
`signs:srv-decoy-touch:<target>:more`.

`srv-signs-unread` has the dedupe key `signs-unread:<target>` and the fixed reason of the connection, or "neither log could be read on
the server", as its cause. One log lost for 3 passes while the other is read has `signs-unread:<target>:auth` or `:access`.

**On this PC** (`security-checks.md` section 19.7, the owner's switch `signs.thisPc`): `host-proxy-ca` (review, high with a proxy variable),
`host-attack-tool` (review), `tool-artex-marker` (info), `host-signs-more` (review) and `host-signs-stuck` (review). Fixed titles and causes, empty `proposal`, dedupe keys
without a process id, cooldown 24 hours, raised as a standing state (section 1.2). None is a machine health rule.
