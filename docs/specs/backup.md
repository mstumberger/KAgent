# Backup (v0.0.4)

`kagentd backup` writes one file with everything KAgent stores that cannot be made or fetched again, reads it back to check it, and then
removes old backups by a fixed rule. Status: B1, B2 and B3 are built; B4 is not. It is security work: the file holds the owner's private data.

Stages, one pull request each: **B1** make, list, verify, tidy, and the protection of the folder. **B2** restore into an empty folder.
**B3** the keys, encrypted. **B4**, only if the owner wants it: a Settings page and a daily time.

## 1. Commands

```
kagentd backup [--to DIR] [--with-keys] [--dry-run]     make one, check it, tidy
kagentd backup list [--to DIR]                          the backups of a folder: time, size, commit, with keys or not
kagentd backup verify FILE                              read all of it and compare
kagentd backup restore FILE --into DIR                  unpack into an empty or new folder (B2)
```

- They read the files themselves and never call the daemon, so they work while KAgent runs and when it does not start.
- `--dry-run` prints what would go in, by store and size, and what would be left out: the keys, what can be downloaded again, and every entry
  that is dropped or is no file, each with its reason (the first 20 of those, then their number). It writes nothing, not even a folder.
- `--with-keys` asks for a passphrase at the terminal (section 5.1), as do `verify` and `restore` for a file that ends in `.gpg`.
- Exit codes: 0 good; 1 failed, no backup was made; 2 wrong use; 3 a backup was made and checked, but a file could not be read (named).
- The last lines say where the file is, its size, what was left out, and, when the folder is on the same disk as `<data>`: "This backup
  is on the same disk as KAgent. It does not help when the disk fails: use --to with another disk."

## 2. The folder and the file

- Default folder: `$XDG_DATA_HOME/kagent-backups` (`~/.local/share/kagent-backups`), under `KAGENT_HOME`: `$KAGENT_HOME/backups`. It is beside
  `<data>`, so a backup never holds a backup. A `--to` inside `<config>` or `<data>` is refused.
- KAgent makes the folder with mode 0700. An existing one that others can write is refused. Files are 0600; a file system that does not keep
  that mode (FAT, some network shares) is refused, for an encrypted file too: copies of the databases stand in the folder while it is made.
- Name: `kagent-<UTC yyyymmddThhmmssZ>.tar.gz`; with keys `kagent-keys-<time>.tar.gz.gpg`. While it is written: the same name with `.partial`.
- **Format.** 1: the two folders. 2: day files of the time tracker beside them (section 3.3). A backup says 2 only when it holds such
  files, so one without them is read by every KAgent that reads backups. A KAgent that knows format 1 only (v0.0.3 before this
  work) refuses a format 2 file with "use the KAgent that made it, or a newer one" and writes nothing: **such a backup cannot be
  restored by an older KAgent.** Format 1 with a `worklog/` entry is refused as a name no backup has.
- Inside: `kagent-backup.json` first (`{format: 1 or 2, version, commit, createdAt, withKeys}`, what `list` and the tidying read), then `config/...` and
  `data/...` (the layout of a `KAGENT_HOME`), then `worklog/...` (the day files of the time tracker, section 3.3), and `manifest.json` last: size and sum of an entry are known only when it was written, and a file that
  was cut off has no manifest. It opens with `tar` when KAgent is gone.

`manifest.json`: the fields of the first entry again, and `{files: [{path, kind: file|link, size, mode, sha256, target?}],
leftOut: [{path, why}], unknown: [path], unreadable: [{path, why}], blanked: [path], fetchAgain: [path],
linksOut: [{path, why}], vanished: [path], keyring: [name]}`. `keyring` is only in a backup without keys: the kind and id of each entry of the
desktop keyring (section 5), never its value. It never holds a key or a file's content.
The sums find damage, not an attacker: who can write the file can write new sums.

## 3. What goes in

One table in the code (`backup/stores.rs`) gives every entry of `<config>` and `<data>` a class. The first match wins, from the most exact name.

| Class | In the file | Why |
|---|---|---|
| `keep` | yes | the owner's data, or KAgent's memory of what it did |
| `db` | a clean copy (section 4) | SQLite in WAL mode |
| `key` | only with `--with-keys` | a secret, or a list of who may use KAgent |
| `fetch` | no, named in `fetchAgain` | can be downloaded again |
| `drop` | no | made again by itself, or of use only to the process that wrote it |

**A name the table does not know is kept**, listed in `unknown` and printed: a new feature's data is never lost silently. Two exceptions, whatever
the folder: `*.secret` is a `key`, and `*.tmp`, `*-wal`, `*-shm`, `*.partial` are `drop`.

### 3.1 `<config>`

| Class | Entries |
|---|---|
| `keep` | `settings.json`, `providers.json` (section 5), `projects.json`, `allow-list.json`, `allow-list-rules-backup.json`, `check-approvals.json`, `mcp.json`, `triggers.json`, `mail-watch.json`, `markets.json`, `market-rules.json`, `skill-projects.json`, `skill-sources.json`, `telegram.json`, `telegram-strangers.json`, `telegram-pins.json`, `telegram-unanswered.json`, `agents/`, `coders/`, `workflows/`, `memory/`, `memory.bak-*/`, `models/`, `skills/`, `skills-imported/` |
| `key` | `token`, every `*.secret`, `calendar.json` (the fallback of the Google sign-in), `providers.json.v2.bak` (can hold provider keys), `agent-tokens.json`, `capture-keys.json`, `gateway/`, `gateway-key.json`, `remote-devices.json`, and the copy of such a record that KAgent moved aside because it could not read it (`agent-tokens.damaged`, `capture-keys.damaged`, `gateway-key.damaged`, `remote-devices.damaged`): it holds what the record held |
| `drop` | `skills-imported.staging/` |

### 3.2 `<data>`

| Class | Entries |
|---|---|
| `keep` | `sessions/` (text, images, artifacts), `audit.jsonl` and the sealed `audit.*.jsonl`, `changes/`, `alerts.json`, `tasks.json`, `tickets/`, `ticket-signals.json`, `desk/`, `triggers/`, `mail-watch/` (what a mailbox watch has seen, its receipts and decisions), `runs/`, `outcomes.json`, `scorecard.jsonl`, `review/`, `self/`, `comparisons/`, `evalsets/`, `backtests/`, `recordings/`, `answers/`, `<data>/plans/`, `widgets/`, `diagrams/`, `deep-research/` (the reports of deep research), `coders/`, `readiness/`, `sentinel/`, `migrations/` without each run's `backup/`, `skill-usage.json`, `code-graph.json`, `capture-items.json`, `push-addresses.json`, `reader-sites.json`, `calendar-state.json`, `calls.json`, `health-weekly-history.json`, `training/` without its `env/`, `cache/` and `work/`, `models/*.json`, `models/root.json.previous`, `models/modelfiles/`, `seccheck/` (the evidence files of the security checks; its database is a `db`) |
| `db` | `tracker.sqlite`, `usage.sqlite`, `net.sqlite`, `markets.sqlite`, `seccheck/seccheck.sqlite` |
| `key` | `models/router.key`, `migrations/*/backup/` (copies of `providers.json`) |
| `fetch` | `llama/`, `speech/`, `ocr/`, `skill-sources/`, a model file (`*.gguf`, `*.safetensors`, `*.bin` over 50 MB) anywhere |
| `drop` | `logs/`, `mcp-logs/`, `task-out/`, `screenshots/`, `prompt-cache/`, `research/` (tokens of runs in progress), `training/{env,cache,work}/`, `models/router-xdg/`, `models/router-no-cache/`, `models/presets.ini`, `models/router.json`, `memory-vectors.json`, `footprint-sweep.json`, `heartbeat`, `last-kernel`, `listen-start.stamp`, `window.json`, `screen-watch.json`, `netguard-sniffer.json`, `app-profile/`, `widget-profile/`, `window-profile/`, `reader-profile/`, `browser-profile/` |

**The security checks go into every backup** (the owner's decision, 2027-01-01): the proofs, the site tokens, the decoy paths, the findings
and their evidence, also without `--with-keys`. A plain backup file therefore holds them in the clear: keep it as safe as one with keys.

What the owner loses by the `drop` rows, said in the report: sign-ins in KAgent's own browser, the full text of old large tool results (the
conversation keeps the short form), and screenshots.

### 3.3 Outside the two folders

**The day files of the time tracker go in** (`time-tracker.md` section 12.4), when the owner's setting `tracker.worklog.folder` is set: they are
his record of his hours, small, and made by hand. The command reads the setting from `settings.json` itself.

- The folder is the owner's and not KAgent's: his other tools use it, and the setting can name any folder, a whole home folder too. So only
  what the tracker reads there is taken: a plain file named `DATE.json` (`2026-11-03.json`) in a folder directly under it (`<Month>/`, or any other
  one folder, as section 12.4 reads them). Everything else in the folder stays out, and the report says so.
- In the archive they are `worklog/<Month>/DATE.json`. No link is followed below the folder: a linked month folder or day file is named under the
  links and is not in the backup.
- A folder that is set and is not there (a disk that is not mounted, a setting that is out of date) or cannot be read is `unreadable`: exit 3.
  The backup is made without the time files and the report names the folder.
- A folder inside `<config>` or `<data>` is walked with them and not a second time: what a backup takes of those folders is in
  it, under its own path, and the format stays 1. The report counts the day files where they are and says that the folder lies
  inside KAgent's own. **When it lies in a part of the data that a backup leaves out** (`data/research`, `data/logs`), its day
  files are not in the backup: that is `unreadable` (exit 3), with how many of how many are missing, and the advice to set the
  folder outside KAgent's own.
- **Settings that cannot be read are said.** A `settings.json` that is there and is not valid JSON, is larger than 16 MB or is a link
  cannot say where the time files are: `config/settings.json` is `unreadable` (exit 3) with that reason, and no time file is in the
  backup. The same for valid JSON of another shape: a file that is no object, a `tracker.worklog.folder` that is no text. A
  missing file means "no folder is set", and so does a text that is no full path (as for the tracker itself).
- A linked folder under the time folder is named under the links when it has a month's name or holds a day file: the tracker reads
  day files through a linked folder of any name, so the hours behind one are never dropped without a line. A link to anything
  else is skipped without one: the folder can be a whole home folder.
- The report of a backup and of `--dry-run` names the folder and the number of day files.
- Restore puts them into `<into>/worklog/` and writes nothing into the owner's folder (section 7).

Not in a backup: the models folder (`models-folder.md`), the installed programs (`install.md`), the root helper and its undo copies, the systemd
units, `~/.config/kagent-agent/token`, and work folders of runs and coders. Those lie in the project (`<project>/.kagent/worktrees/`) and
belong to its git repository. The report names the models folder by its path (the setting `models.dir`, or `~/models`), in a backup and in
`--dry-run`, and says that uncommitted work of a run is not in the backup.

### 3.4 Links and odd files

A symbolic link is stored as a link and never followed. A link that leaves the two folders (a skill of another tool, `skills.md`) is printed: its
content is not in the backup. When a whole store is such a link (`<data>/sessions` on another disk), it counts as `unreadable`: exit 3. Sockets, pipes and devices are left out. A file name that is not UTF-8, or that has a control character in it, is `unreadable`: restore refuses such a name, so it never goes in.

A link's target is stored as it is written. Where the archive format cannot hold it as written (over 100 bytes with `//` or `/./`), the check compares the
two names part by part; restore always uses the list's text.

## 4. How one is made

1. **Lock.** `flock` on `.lock` in the backup folder; a second run ends with 1 and says so. A `.partial` older than the lock's holder is removed.
2. **Room.** The kept sizes are added up. Less free space than that plus 10 % or 200 MB, whichever is more: refused before anything is written.
3. **Files.** The last name of a path is opened with `O_NOFOLLOW`; only the two folders themselves may be reached through a link. KAgent replaces its JSON files whole (`config.md` section 1), so
   a copy is the old or the new one, never half. What goes into the sum is what was read: size and sum are taken from the same bytes.
4. **Growing files.** `*.jsonl` is read up to its size at the start and cut after the last line break.
5. **Databases.** Opened read-only, 5 s busy timeout, `VACUUM INTO` a file in a private 0700 folder inside the backup folder, then
   `PRAGMA integrity_check` on the copy. The live database is never written, checkpointed or copied as a file.
6. **Write** the archive to `.partial` (0600, exclusive create), then `fsync`.
7. **Check.** The file is opened again and read in full; every entry must match the manifest, with none missing and none extra. The audit log's
   chain is checked with `audit::verify` on a copy unpacked into the private folder; a broken chain is a warning, not a failure: the archive holds
   what was read, and `kagentd audit verify` says whether the live log is broken.
8. **Rename** without replacing, `fsync` of the folder. Only now it is a backup. Then tidy (section 6).

An error, Ctrl+C or a TERM removes the `.partial` and the private folder. After a kill the next run does it.

**Why not a plain copy of the folders:** in WAL mode the newest content is in the `-wal` file. On 2026-12-30 a copy of a database's main file alone,
with a write open, had no table; `VACUUM INTO` from a read-only connection had all 5,000 committed rows.

**Accepted:** files are read one after another. A session and the usage counter can be seconds apart. A file that vanishes while the run reads
is left out and named, exit 0: it was deleted, not unreadable.

## 5. Keys

- **Without `--with-keys`** no entry of class `key` goes in, and in the copy of `providers.json` every non-empty `apiKey` is set to `""` (also under
  `credentials`), and so are the values of `headers` whose name speaks of a sign-in (`auth`, `key`, `token`, `secret`, `cookie`, `password`), named in `blanked`. If the file cannot be parsed it is left out and named, never copied as it is.
- **The backup is private anyway.** A key typed into a conversation or a memory is in it. The output says: "It contains your conversations.
  Keep it as private as your home folder."
- Most keys are not in the two folders at all but in the desktop keyring. The report lists by name what must be entered again after a restore:
  the key files that were left out, and each entry of the keyring by its kind and id (`provider key "acme"`). For that a backup without keys asks
  the keyring for the names of KAgent's entries (attribute `app=kagent`) and writes them into `keyring` of the manifest. It reads no value and
  does not unlock the keyring. The report of the backup and the report of its restore both print them. When no keyring answers (or the instance
  is under `KAGENT_HOME`) the list is empty and the report says only that the keys of the keyring are not in it.
- `runs.secret` is a key. Without it the waiting starts of the queue and the triggers do not verify in a restored copy and start nothing
  (`factory.md` 12.4, `triggers.md` section 2). That is the safe side and is said in the restore report.

### 5.1 `--with-keys` (B3)

- Every entry of KAgent in the desktop keyring (attribute `app=kagent`) goes in as `keys.json` (`[{kind, id, label, value}]`), the last file before the
  list, and every entry of class `key` as a file. The access token `<config>/token` is never put in: a restored KAgent makes a new one. When no keyring
  answers, `keys.json` counts as `unreadable`: exit 3. An instance under `KAGENT_HOME` has no keyring (`secrets.rs`).
- The whole file is encrypted with a passphrase by the system's `gpg --symmetric` (AES-256), found through `platform::trusted`. The archive goes to it
  through a pipe: nothing with a key is on the disk unencrypted, `providers.json` and the private folder of section 4 included. `gpg` runs with an empty
  folder of its own, so the owner's keys, settings and agent play no part.
- `gpg` gives out the content of a changed file and says only at the end that it was changed. So a read counts only when it came to the end and `gpg`
  ended well.
- The passphrase is typed twice at the terminal (`/dev/tty`) without echo, at least 12 characters, and is the first line of `gpg`'s input. It is never an
  argument, an environment variable, a setting or a log line. No terminal, no `gpg`, or a keyring that
  stays locked: refused with the reason.
- Lost passphrase, lost backup: said before it is typed.

**Why `gpg` and not a package:** the `age` crate would add 77 packages to `Cargo.lock` (checked 2026-12-30, version 0.13.0). A format of our own on the
`ring` we already have would be home-made and open only with KAgent. `gpg` adds nothing and its files open without KAgent. Tried with gpg 2.2.27: the passphrase through a
file descriptor works, and a wrong one gives nothing.

## 6. Tidying

- Kept: the newest 7, and besides them the newest of each of the last 4 ISO weeks and of the last 6 months that have one (UTC).
- It runs only after a new backup passed its check, in that backup's folder, and counts files with and without keys apart.
- Removed is only a regular file, owned by the user, with exactly KAgent's name pattern, whose first entry is a manifest of a known format. An
  encrypted one is judged by its name and its first byte (what `gpg --symmetric` begins with). Everything else in the folder is left alone. The new backup is never removed.
- Each removed file is printed. A failure to remove is a warning.

## 7. Restore (B2)

- `--into` must be empty or not there; it is made 0700. `<config>`, `<data>`, and any folder inside them are refused. There is no `--force`.
- The file is untrusted input. Refused before the first write: another `format`, an absolute path, `..`, a path not under `config/` or `data/` and
  not a day file of the time tracker (`worklog/<one folder>/DATE.json`, a file), a
  path twice, a path below a file or a link, a kind other than file and link, an entry the manifest does not name, a control character in a name,
  over 1,000,000 entries, a name over 16 KB, or a size or sum other than the manifest says. So the file is read three times: the heads alone, all of it
  against its list, and once more to write. Links are made last, and nothing is written through one. Modes are limited to 0700 and 0600.
- Each file is compared with its sum while it is written. A difference stops the restore, and what it made is removed.
- Every link is printed with where it leads, however many there are (the other lists of the report stop after 20 lines and give the number of the
  rest): in a backup that is not the owner's own it could lead KAgent to write elsewhere. Settings of a foreign
  backup can hold hooks and triggers too, so the owner restores only his own. The sums do not prove who made a file (section 2).
- `keys.json` is not written to the disk. After the restore each key is offered for the keyring by its kind and id, never its value, and goes in only on
  the owner's yes. One that is there already is skipped; a different one is said to be replaced. It is the one keyring of the login: a KAgent that runs
  now uses it too.
- The day files of the time tracker are unpacked into `<into>/worklog/`. Nothing is written into the folder they came from: it is outside
  KAgent's folders and can hold newer files. The report says how many there are, names the folder of the restored setting
  `tracker.worklog.folder`, and prints the command that copies them there without replacing a file.
- The report names the keys that must be entered again: the key files that were not in the backup, and the entries of the desktop keyring by
  kind and id (section 5).
- The report says how to look at it (`KAGENT_HOME=DIR kagentd serve` with another `KAGENT_PORT`) and warns: **a restored copy has the same tasks,
  triggers and Telegram pairing. Do not let two KAgents work at once.** When the restored settings name a folder for the time
  files, it says that too: that folder is outside the copy, so a KAgent started on the copy tracks time into the files the owner's
  KAgent writes.
- Moving it into place is by hand in this version, with KAgent stopped. The commands are printed: the old folders are renamed, never deleted.
- The restored folder is not on the list of section 8 until it is in its place: the agent could read it there. It is for the owner to delete or move.
- Undo records name their copies by full path (`<data>/changes/...`), so old changes can be undone only when the data lies at its old place again.

## 8. What the agent may do

- The backup folder joins the credentials of `hooks/protect.rs` as a folder (`token-guard.md` section 1), as does any `kagent-*.tar.gz`, `.gpg` or
  `.partial` file wherever it lies: refused to every tool that reads, in every mode. A backup holds what the agent is refused elsewhere: the time
  records and captures that wait for review.
- Shell and terminal: `kagentd backup restore` and `--with-keys` are refused like a credential read (`token-guard.md` section 2). `kagentd backup`
  asks in every mode, never through the allow list or an Always rule, and `--to` is shown on the card. `list`, `verify` and `--dry-run` ask as any
  command does. A name with a wildcard is refused when it meets a backup that is there. Not seen: a folder elsewhere (`/media/usb`) copied as a whole.
- No tool, no `/api/agent/*` route and no MCP tool is added.

## 9. Packages

`tar` 0.4 (MIT or Apache-2.0) without its default features: with `filetime` 2 packages new in `Cargo.lock`. Its own unpacking is not used; section 7
reads entry by entry. `flate2`, `sha2` and `rusqlite` are there already.

## 10. Code

`crates/kagentd/src/backup/`: `mod.rs` (the commands), `stores.rs` (the table), `collect.rs` (the walk), `manifest.rs`, `folder.rs` (lock, room, leftovers),
`snapshot.rs` (one file or database while KAgent runs), `outside.rs` (the day files of the time tracker and the name of the models folder), `write.rs`, `check.rs`, `tidy.rs`, `report.rs`; `restore.rs`, `source.rs`
(a file to read, encrypted or not), `locked.rs` (`gpg`), `keys.rs` (what is asked, the keyring's part), `make.rs`. The keyring as a whole:
`secrets/all.rs`; the prompt: `kagent-core/src/platform/hidden_input.rs`. Section 8 is
`hooks/protect/backup.rs`, called from `protect.rs`, `protect/boundary.rs` and `tools/shell.rs`. The program as a whole: `tests/backup_command.rs`, and `tests/backup_restore.rs` with a real daemon on a restored folder.

## 11. Tests

Temporary folders, made-up keys and a made-up keyring only. A test that finds itself outside `KAGENT_HOME` stops.

- **The table is complete:** the test reads the names in the code (`<config>/x`, `<data>/x`, `config.join("x")`) and fails on one without a class.
- **A full home:** one file of every class. The archive holds exactly the `keep` and `db` rows; each made-up key is searched for in the unpacked bytes.
- **While writing:** threads append to a session, replace settings and insert into a database during a backup; the result verifies, every JSON
  parses, and every row committed before the start is there.
- **Damage:** one changed byte, a cut file, a missing and an extra entry each fail `verify`.
- **Stopped at each step** (error, TERM, kill): no file with a backup's name, the next run cleans up, older backups untouched.
- **Tidying:** a table of dates; foreign files, links and a wrong manifest stay.
- **Restore:** every refusal of section 7 with a hostile archive; a daemon on the restored folder shows the same sessions, memory and tickets.
- **The agent:** each command of section 8 and each read of a backup in every permission mode.
- **Set aside:** a key record that was moved aside as damaged is in no backup without keys, and is in one with keys and comes back
  (`tests_keys.rs`). The names read as set aside: `x.damaged`, `x.json.damaged`, `x.json.damaged-<time>`, `x.json.bad`, `x.json.bad.N`.
- **A keyring that hangs:** a call of the desktop keyring that gives no answer in 120 seconds ends with an error (`keys.rs` `run_within`);
  the test runs the helper with a short wait, and a second one reads that each of the four calls goes through it with 120 s.
- **Names:** a name with a control character (a tab, an escape) is `unreadable` when the backup is made, by the same test restore
  has, and the check of a backup (`verify`, and the read-back of `make`) runs restore's test of the names: what restore would
  refuse is no good backup (`tests_odd.rs`). A time folder in a left-out part, a linked folder with day files, settings of
  another shape (`tests_worklog.rs`).
- Known: a linked folder directly under the time folder is read one level deep to see whether it holds day files, so a link to a
  mount that does not answer can hold the command. Already on master and not changed here: a link whose target holds `//` or
  `/./` is rewritten by the archive library while the list keeps the original, so the read-back fails and no backup is made
  (`write.rs`; read in the library's source, not reproduced; `docs/TODO.md`).
- **Format and settings** (`tests_worklog.rs`): format 2 only with day files; format 1 with a `worklog/` entry, 0 and 3 are refused;
  a folder inside KAgent's own is counted where it is; settings that are not JSON, too large or a link are named; the restore's
  report warns of a trial run that writes into the time folder of now.
- **Time files:** the day files of a folder with other files in it go in, and nothing else of it; a folder that is not there is named; restore puts
  them under `worklog/` and refuses any other name there.
- **Odd files and no room:** a socket and a pipe in a store stay out, a name that is not UTF-8 is `unreadable`, a file deleted after the walk is
  named as vanished, and a home larger than the free space is refused with no file made. A device needs root to make and has no test.
- **The reports:** every link of a restore is printed; the keyring's entries are named without a value; the models folder and the dropped
  entries of `--dry-run` are named.
- **Keys:** a wrong passphrase gives nothing; no key or passphrase in the output, the log, `/proc/<pid>/cmdline`, the environment or a file.

## 12. Not verified

- The two tables were made from the specs and a search of the code for names; the first test of section 11 checks them against the code. A name that is
  put together at run time is seen by neither: such a store is kept and named as unknown.
- Time and size with a large `<data>`, and how long `VACUUM INTO` holds a large `net.sqlite` while the daemon writes.
- KWallet: the keyring's part was tried with GNOME Keyring on a bus of its own, not with the wallet of Plasma. Nor whether a keyring answers without a
  desktop session (`ssh`).
- `gpg` 2.4 (Fedora, Arch); tried with 2.2.27.
- The names of the keyring's entries in a backup without keys: tried with a made-up keyring only. Not tried: whether a real keyring that is locked
  gives the names without asking for its password.
