# Spec: the allow list of commands (U3, v0.0.3)

The owner's decisions of 2026-12-05 (`plans/root-updates-allow-list.md` sections 2 and 3): an
ALLOW LIST of commands for the `shell` tool. An entry is one program plus fixed, anchored
argument patterns, no shell operators. A shell call that matches an entry runs without a card,
from the chat and from voice (every entry applies from voice: the owner decided this). Only the
owner adds, edits and removes entries, in Settings -> Tools and permissions -> Permissions. The old "Always-allow rules" of the
shell tool (`settings.rules`, tool + first two words) are carried over into the list once, or
shown as not carried over with the reason.

Security work: a "never" in this spec is never loosened. When in doubt a call does not match,
and the normal card appears.

## 1. What a match changes, and what it never changes

A match turns one answer of the permission engine from "ask" into "allow", and nothing else
(`PermissionEngine::evaluate_listed`, `permission.rs`). The engine's order stays; the match is
looked at after these steps, so none of them is ever skipped by an entry:

1. a per-tool `deny` override;
2. read-only mode: a command that is not read-only by the existing assessment is refused in
   `read-only` mode, entry or not;
3. plan mode;
4. destructive (the detector of `safety::destructive_reason`, KAgent's own configuration, a
   credential, KAgent's own API, `token-guard.md`): asks in every mode, entry or not;
5. an outside agent's call: asks;
6. a per-tool `ask` override for `shell`: asks, entry or not (the owner's stricter word wins).

A match never applies to a call that is privileged, a root action or `always_ask` (any `shell`
call with `sudo: true`, a root program in the text), nor to `background: true`. In `trusted` and
`full` an unprivileged shell command already runs without a card; the list matters in `ask`, and
from voice.

### 1.1 Where it applies

| where the call comes from | the list applies |
|---|---|
| the owner's chat (session origin chat, alert, or the window's own `ui` calls) | yes |
| voice: live, auto, routed, pipeline (`Origin::Voice`) | yes, every entry (the owner's decision 4) |
| Telegram | no |
| an outside agent (MCP, `/api/agent/*`, `kagent`) | no |
| a task or schedule, a workflow, a subagent | no |

The places marked "no" keep what they had before for every other tool. Before U3 an Always rule
of the shell tool also let a task or a subagent run that command without a card in mode `ask`;
after U3 it asks there (a task's `onApproval` decides). That is the stricter side, on purpose:
nobody is there to see what runs. The test is the one of root actions
(`agent/root_calls.rs`: an outside caller, a subagent, the session's origin).

### 1.2 What runs

A matched call does not go through `bash -c`. It runs the entry's stored absolute program
directly with the parsed arguments (`execve`, no shell, no `PATH` lookup, stdin empty), in the
call's `cwd`. A path argument runs in its resolved form (section 3.4). So what was matched is
exactly what runs; a program planted in a `PATH` folder is never started by an entry.

### 1.3 The audit log

The tool call's audit record (`config.md` section 6) carries `"allowEntry": "<entry id>"` when the
list allowed it; the entry's `uses` and `lastUsed` are counted by the daemon.

## 2. An entry

Stored in `<config>/allow-list.json` (section 6), shown and edited in Settings -> Tools and permissions -> Permissions:

```json
{"id": "al_3f9a12c0", "program": "/usr/bin/git",
 "args": [{"kind": "literal", "value": "log"},
          {"kind": "oneOf", "values": ["--oneline", "--stat"]},
          {"kind": "integer", "min": 1, "max": 50}],
 "rest": {"pattern": {"kind": "path", "under": "/home/o/work"}, "max": 4},
 "note": "", "source": "owner", "addedAt": "2026-12-05T10:00:00Z", "uses": 0, "lastUsed": null}
```

- `program`: the absolute, resolved path (symlinks followed) of one program, stored when the entry
  is added (section 3.1). The owner may type a bare name (`git`): it is resolved through the fixed
  path of section 3.1, never through `$PATH`.
- `args`: 0 to 16 patterns, one per argument, in order. The argument count is fixed: a call with
  fewer or more arguments does not match, unless `rest` is set.
- `rest`: optional; after the fixed arguments, 0 to `max` (1 to 32) more, each matching `pattern`.
- `source`: `owner` (the editor), `card` (the card's Always, section 5), `migrated` (section 7).
- `note`: the owner's words, at most 200 characters, never read by the agent.
- `uses`, `lastUsed`: counted by the daemon on every run the list allowed.

### 2.1 Patterns (a small fixed set; no free regex)

| kind | matches | limits |
|---|---|---|
| `literal` | exactly `value` | one plain word: 1 to 256 characters, no space, no quote, none of section 3.2's |
| `oneOf` | exactly one of `values` | 1 to 16 values, each like a literal |
| `integer` | decimal digits only, value from `min` to `max` | no sign, at most 18 digits, `0 <= min <= max` |
| `path` | an absolute path that resolves under the folder `under` | section 3.4 |
| `name` | a simple name: `[A-Za-z0-9_][A-Za-z0-9._+@:-]{0,127}` | no `/`, never starts with `-` or `.` |

Every pattern is anchored to the whole argument (no partial match). A pattern other than a
`literal` or `oneOf` never matches an argument that starts with `-`: an option is only ever a
value the owner wrote himself (so `name` cannot become `--output=/x`). No free regex: a regex
from the owner could not be shown to stay anchored, bounded and readable in words, and the five
kinds cover the known uses.

## 3. Matching, on the parsed command

`allowlist::match_command(entries, command)` (`kagent-core/src/allowlist/`). Any step that fails
means "no match", and the call is judged as before.

### 3.1 The program

- A bare name (`git`) is looked up in the fixed path `/usr/local/sbin:/usr/local/bin:/usr/sbin:
  /usr/bin:/sbin:/bin`, never in the daemon's `$PATH` (which may hold `~/.local/bin`, a folder the
  agent can write). A word with `/` must be absolute; a relative one (`./git`) never matches.
- The found file is resolved (symlinks followed) and compared with the entry's stored path.
- The resolved file must be trusted, at add time and again at every match: a regular executable
  file owned by root and not writable by group or others, in folders that are all owned by root
  and not writable by group or others (a sticky world-writable folder such as `/tmp` is not
  trusted). Nobody but root can then put another program in its place. A setuid or setgid file
  is refused (section 4).

### 3.2 The text

The command text must be ONE simple command of plain words. It is refused when it holds any of
`; & | < > ( ) $ \` \ # * ? [ ] { } ~`, a new line, a control, invisible or direction-changing
character (`safety::hidden_char`), even inside quotes: no operators, substitutions, redirections,
globs, brace or tilde expansion, comments, escapes, and no second command. Single and double
quotes are read as bash reads them (`safety::simple_argv`, the existing lexer of `safety/lex.rs`);
whatever the lexer finds odd, writing a file or running as root is refused. A leading variable
assignment (`A=1 git`) or prefix (`env`, `nice`, `timeout` ...) is not a program (section 4).

### 3.3 The arguments

Argument `i` must match pattern `i` of the entry; the count is fixed (section 2). The first entry
in list order that matches wins. The per-program options of section 4 class E never match.

### 3.4 Path patterns

`under` is an absolute folder, resolved when the entry is saved (symlinks followed), never `/`.
An argument matches when it is an absolute path with no `.` or `..` part and no empty part
(`//`), and its resolved form (symlinks followed for the part that exists; a part that does not
exist yet cannot be a link) is `under` or inside it. The call runs with the resolved form, so a
link changed between the check and the run does not move it. A resolved path in a sensitive
place is refused (section 4, class G) whatever `under` says.

### 3.5 The same detectors again

At match time the whole command text also goes through `safety::destructive_reason`, `platform::installs` (class J), `safety::wide_search` (class K),
`runs_as_root`, and the token guard (`protect::protected_command`, `credential_command`,
`own_api`). Any hit: no match (and the engine asks anyway, section 1).

## 4. What is never allow-listable

Refused when the entry is added or edited (with the reason in words), refused again when it is
loaded from the file, and refused again when a call is matched: enforced, not only hidden.

| class | what | why |
|---|---|---|
| A | root or another user: `sudo`, `sudoedit`, `doas`, `pkexec`, `su`, `run0`, `runuser`, `setpriv`, `chroot`, `nsenter`, `unshare`, `capsh`, `systemd-run`, `machinectl`, the root helper `kagent-priv`, any setuid or setgid file; any call with `sudo: true` | a root command asks every time (priv-ops.md section 8) |
| B | shells: `sh`, `bash`, `dash`, `zsh`, `ksh`, `mksh`, `fish`, `csh`, `tcsh`, `yash`, `rbash`, `busybox`, `toybox`, `nu`, `elvish`, `xonsh`, `pwsh` | they run any text as code |
| C | interpreters and programs that run code from an argument, a file or their own commands: `python*`, `pypy*`, `ipython*`, `perl*`, `ruby*`, `irb`, `php*`, `lua*`, `luajit`, `node*`, `deno`, `bun`, `tclsh*`, `wish`, `expect`, `R`, `Rscript`, `julia`, `java`, `jshell`, `groovy`, `scala`, `guile`, `racket`, `sbcl`, `awk`, `gawk`, `mawk`, `nawk`, `gdb`, `lldb`, `sqlite3`, `psql`, `mysql`, `mariadb`, `vi`, `vim`, `nvim`, `ex`, `ed`, `emacs` | a pattern cannot limit the code they run; a script file the agent can write would change what an entry does |
| D | programs that start another program: `env`, `xargs`, `nice`, `nohup`, `time`, `timeout`, `stdbuf`, `ionice`, `chrt`, `taskset`, `setsid`, `watch`, `flock`, `parallel`, `strace`, `ltrace`, `valgrind`, `script`, `ssh`, `dbus-send`, `gdbus`, `busctl`, `qdbus`, `xdg-open`, `gio`, `kioclient`, `kioclient5`, `kde-open`, `gtk-launch`, `exec`, `eval`, `command`, `builtin` | the program they start is not the entry's |
| D2 | build tools and package runners that run a project's code: `make`, `gmake`, `cmake`, `ninja`, `meson`, `cargo`, `go`, `npm`, `npx`, `pnpm`, `yarn`, `pip*`, `pipx`, `uv`, `uvx`, `poetry`, `pdm`, `hatch`, `tox`, `nox`, `pytest`, `gradle`, `gradlew`, `mvn`, `ant`, `sbt`, `rake`, `bundle`, `gem`, `composer`, `just` | the code is in the working folder, which the agent can write |
| E | options that run code or write elsewhere, per program: `git` `-c`, `--config-env`, `--exec-path`, `--upload-pack`, `--receive-pack`, `--ext-diff`; `find` `-exec`, `-execdir`, `-ok`, `-okdir`, `-delete`, `-fprint`, `-fprint0`, `-fprintf`, `-fls`; `sed` `-i`, `--in-place`, `-f`, `--file`; `tar` `--to-command`, `--use-compress-program`, `-I`, `--checkpoint-action`, `--info-script`, `--new-volume-script`, `-F`; `rsync` `-e`, `--rsh`, `--rsync-path` (also in the `--x=y` form) | they make a harmless program run another one |
| F | what the existing detector calls destructive (`safety::destructive_reason`): delete, overwrite, kill, power, disk, throwing away git work, removing packages; checked on the entry's words (the program, every literal and every `oneOf` value together: more words can only find more) and on every call | destructive asks in every mode (tools.md section 16) |
| G | KAgent's own configuration, token or API and other credentials (token guard): a word the token guard flags (`protected_command`, `journal_command`, `refusal`: a credential, or the port of the API as an address on this machine); a literal or `under` folder inside, or a matched path resolving inside, `<config>`, `<data>`, `/etc/kagent`, `~/.ssh`, `~/.gnupg`, `~/.password-store`, `~/.local/share/keyrings`, `~/.aws`, `~/.kube`, `~/.docker`, `~/.codex`, `~/.netrc`, `~/.git-credentials`, `/root`, `/etc/shadow`, `/etc/gshadow`, `/etc/sudoers`, `/etc/sudoers.d` | the agent never reads a credential nor reaches its own API (token-guard.md) |
| H | text the lexer decides is not one plain simple command (section 3.2) | it could do more than its words say |
| I | capture and firewall programs (`network-guard.md` S-28): `tcpdump`, `tshark`, `dumpcap`, `tcpflow`, `ngrep`, `nft`, `iptables*`, `ip6tables*`, `ebtables`, `arptables`, `ufw`, `firewall-cmd`, `firewall-offline-cmd`, and the multi-call programs `xtables-nft-multi`, `xtables-legacy-multi`, `xtables-multi` | they read other people's traffic or cut the network; `dumpcap` may hold file capabilities and capture without root. A link is judged by the file it ends at as well as by its own name, so no other name of the same program passes. Spec of 2026-12-05; enforced in code from N10 (`allowlist/refuse.rs`) |
| J | installs (#309): a line `platform::installs` reads as installing software (`tools.md` section 5: `apt install`, `apt-get install`, `dnf install`, `pacman -S`, `flatpak install`, `snap install`, `pipx install`, any `pip install`, `npm install -g`, `cargo install`, `rpm -i`, `pkcon install` ..., and the upgrades that install software without root: `pkcon update`, `flatpak update`, `snap refresh`, `pipx upgrade`, `npm update -g`, `brew upgrade`, `cargo binstall`, `rustup toolchain install`, `dpkg --unpack` ...; behind a wrapper, in `$(...)` or in literal text fed to a shell too, and a shell fed text that cannot be read first; the full table is there); checked on the entry's words (as class F) and on every call | an install asks every time, in every mode, and names the package on its card |
| K | a search of the whole disk (#309): `find`, `fd`, `du`, `tree`, `ls -R`, `rg`, `ag`, recursive `grep` whose path is `/` after lexical normalisation, or whose working folder is `/` (`safety::wide_search`; not a listing at most 2 levels deep, and the pattern of `grep`, `rg`, `ag` is not a path); checked on the entry's words and on every call | it asks every time; a narrower folder is the way |
| L | cluster programs (`kubernetes.md` section 8): `kubectl` and `kubectl-*`, a dotted name with one of them in it (`microk8s.kubectl`), `oc`, `helm`, `k9s`, `k3s`, `kubectx`, `kubens`, `kustomize`, `flux`, `argocd`, `kind`, `minikube` and the others of `safety::cluster::PROGRAMS` | one line can change or empty a cluster, or print its Secrets; the `kube` tool reads without asking |

Names count by the base name of the word as typed and of the resolved file (`/usr/bin/python3`
resolves to `python3.12`: class C). `*` above means any ending (`python3.12`, `pip3`).

## 5. Who changes the list

- Only the owner's session: the routes of section 6 take the daemon's own bearer token; an agent
  token (`at_...`) gets 403 on them like on every owner route (`server.rs`, `bearer_auth`).
- Never the agent: the `settings` tool has no key for the list (`allowList` is an unknown
  setting) and `rules` is a protected key; the agent API (`/api/agent/*`), its MCP server,
  Telegram, tasks, workflows and subagents have no route or tool that adds, changes, widens or
  removes an entry. `<config>/allow-list.json` and its backup are protected files of KAgent's own
  configuration (`hooks.md` section 5): a file tool or a shell command that writes them is
  destructive (a card in every mode, never remembered). The daemon reads the file at start only,
  and checks every entry again (section 4); an entry that fails is kept in the file, shown as
  "refused: <reason>" and never matches.
- The card's "Always" on a shell call: kept, and it makes the NARROWEST entry: the program of the
  command as typed, resolved, with every argument a `literal` of exactly what was typed, no
  `rest`. Only from the owner's click (`ApprovalVia::Click`); "always" said by voice or sent from
  Telegram counts as once. The card offers Always only when such an entry can be made (every
  check of section 4 passes, no root, no destructive, no outside agent, not Telegram). It no
  longer writes a two-word rule for the shell tool.
- Untrusted input (web pages, tool output, files, an agent's words) is data: nothing read by the
  agent reaches the list or the matching. The list's entries are not shown to the model.

## 6. Storage and routes

`<config>/allow-list.json`, written atomically:
`{"version": 1, "entries": [...], "migration": {"at": "...", "carried": [{"prefix", "entry"}], "notCarried": [{"tool", "prefix", "reason"}]} | null}`.

Each entry is read by itself. One with an unknown field (`argz` for `args`) or a damaged one is not loaded: without the field it would
match another command than the one it was written for. It matches nothing, stays in the file as written, is listed as refused with the
reason, and is named in a notice (`config.md` section 2.1); Remove takes it out. A file that is not JSON is kept as
`allow-list.json.bad` and the list starts empty, with a notice.

Routes (owner's bearer only):

| route | does |
|---|---|
| `GET /api/allow-list` | `{entries: [entry + {words, active, refused}], notCarried, migratedAt}` |
| `POST /api/allow-list` | `{program, args, rest, note}`: checked (section 4), saved; 400 with the reason |
| `PUT /api/allow-list/{id}` | the same body: replaces the patterns, keeps id, `addedAt`, `uses` |
| `DELETE /api/allow-list/{id}` | removes it |
| `POST /api/allow-list/check` | `{command}`: `{entry: id or null, reason}`; matches, runs nothing |

At most 200 entries. `words` is the entry in words: `git (/usr/bin/git) log, one of --oneline,
--stat, a whole number from 1 to 50, then up to 4 more: a path under /home/o/work`.

## 7. Carrying over today's Always rules (once)

At the first start of a daemon with U3, when `allow-list.json` has no `migration`:

1. The whole old `settings.rules` value is written to `<config>/allow-list-rules-backup.json`
   (kept if it already exists).
2. Each rule with `tool: "shell"`: its prefix (the first two words of a command) becomes an entry
   that matches EXACTLY those words and nothing after them: every word a `literal`, no `rest`.
   A two-word prefix is never widened to "anything after these two words" (that would allow
   `git push --force-with-lease ...` from a rule made for `git push`). It is carried over only
   when the entry passes every check of section 4; else it is listed as not carried over with
   the reason (for example "python3: an interpreter runs any code (class C)", "the program is
   not in the fixed path"). A one-word prefix becomes the program with no argument.
3. Every shell rule leaves `settings.rules` (carried or not): the old rule allowed more than its
   words, so it allows nothing any more. Rules of other tools stay exactly as they are.
4. The migration is written to the file; a second start finds it and does nothing (idempotent).
   An entry already in the list with the same program and patterns is not added twice.

The engine ignores any rule of tool `shell` that is in `settings.rules` later (written by hand or
through `PUT /api/settings`). "Allow for this session" of a shell card is unchanged (memory only,
that conversation only).

## 8. Settings -> Tools and permissions -> Permissions

A card "Allowed commands" above the remaining Always-allow rules (now only other tools'):

- each entry: the program (name and path), the patterns in words, when added and how (owner,
  card, carried over), how often used and when last; Edit and Remove; an entry refused on load
  says why;
- "Add a command": program, then one row per argument (kind and value), an optional trailing
  list, a note; the daemon's refusal is shown under the form, word for word;
- "Try a command": a command line, answered with the entry it matches or why it matches none;
- "Not carried over": the old rules that were not converted, with the reason.

## 9. Voice

Every entry applies from voice (decision 4): `Agent::voice_gate` asks nothing for a matched call
in mode `ask`, and its card is not raised; the run is the one of section 1.2. A call that does not
match is asked as before. Root actions are unchanged (priv-ops.md section 8).

## 10. Tests (no root, no network; temporary folders)

- every class of section 4 refused at add AND at match (a refused entry written into the file by
  hand never matches);
- operator, substitution, redirect, glob, brace, tilde, comment, escape, newline and
  hidden-character bypass attempts; a second command; assignments and prefixes;
- `PATH` shadowing: a planted `ls` first in `$PATH` is not what the entry runs; a program in a
  folder the owner can write is refused;
- path patterns with `..`, `.`, `//`, a symlink out of the folder, a sensitive place;
- the engine: read-only mode, destructive, privileged, `sudo: true`, an `ask` override, an outside
  agent, Telegram, a task, a subagent;
- the routes refuse an agent token; the `settings` tool cannot reach the list;
- the migration: a two-word prefix becomes exactly those words, an interpreter and a root program
  are not carried over, other tools' rules stay, the backup, a second run changes nothing;
- voice: a matched call is not asked in `ask`; an unmatched one is.

## 11. Known limits

- A program reads its own configuration: `git status` in a repository whose `.git/config` the
  agent wrote can run a program (`core.fsmonitor`), as can a git alias. In mode `ask` the agent
  needs a card to write that file; in `trusted` and `full` the command ran without a card before
  U3 too.
- The working folder (`cwd`) is free: an entry does not name it.
