# Spec: full control (planned)

What `permissionMode: full` means today, and the plan to make it mean what the owner
expects: an agent (and its subagents) working on a task may edit and run what it is
building without approval cards, and may change its own permission guardrails without
asking. Written from the VST plugin session of 2026-12-07 (`ee98b489`, "I want a vst
plugin for windows"): with full control on, the owner still had to answer cards for
subagent file edits, two build steps died on "not executed: approval timed out"
(`rm -rf * && cmake` in `/home/virus/VST/Schranz/build-linux`), and the owner asked for
exactly this: "i want subagent to work unattended without my constant approval if
working on task in its dedicated folder."

## 1. What full control is today

`permission.rs::PermissionEngine::evaluate_from` decides in this order: a `deny`
override; a remote program (remote_asks) from a remote origin; read-only calls; read-only
mode; plan mode; **destructive** (asks in every mode, full included); an outside agent
(Origin::Agent, always asks); remote ask-first; the shell allow list; **full** (allows
every non-privileged call from chat, `always_ask` tools included); `always_ask` /
privileged (always ask); per-tool overrides; remembered rules; ask-first; trusted; then
the call's own needs.

First of all, before the `deny` override: a call with a refusal (a credential read, KAgent's own API, `token-guard.md` section 2) is
denied in every mode, without a card.

The rule in one table (the owner's words of 2026-12-27: "I allow all execution except rm / destructive"):

| In `full`, from the chat | Calls |
|---|---|
| runs without a card | every other call: edits, builds, programs, network, terminal and window input, and a destructive command that stays inside the conversation's project folder |
| asks, naming the exact thing and showing the whole command | what loses something (deletes, overwrites or writes a file by a redirect to an absolute or run-time name, ends a process, throws away git work, removes packages, power, disks), root, an install, a search of the whole disk, a line whose program cannot be read before it runs, a change of KAgent's own files, `journalctl` on the daemon |
| asks, because it cannot be judged | a destructive line where what it loses is not readable before it runs: a name built when it runs (`rm -rf $DIR`, `$(...)`), a script piped into a shell, a remote or contained shell (`ssh host 'rm ...'`, `docker exec`), the code of an interpreter that starts a program with a danger word in it |
| refused, no card | a command that reads a credential or calls KAgent's own API (`token-guard.md` section 2) |

These lose something and run in `full` without a card, because the check does not know them (not new, `safety/loss.rs`): `rsync --delete`,
`chmod -R`, `chown -R`, `mv` or `cp` over an existing file, `docker system prune`, `git restore`, `git push --delete`, a redirect to a name
with `~` or `..` (`> ~/x`; `> /home/me/x` asks), and the content of a script run by its name.

A redirect that only creates a new file, and a line that cannot be read surely, still ask today: whether they should run in `full` is a
separate decision of the owner, not made here.

So in `full` these still ask: root (privileged) actions, destructive calls
(`rm -rf`, `process_signal`, edits of protected files, which `assess` marks
destructive), per-tool `ask` overrides, and every call from voice/Telegram that is
`always_ask`. On top of the engine, the `settings` tool refuses its protected keys in
every mode (`settings_tool/keys.rs`: `permissionMode`, `rules`, `toolOverrides`,
`toolGroups`, `hooks`, `netguard`, `workflows`, `coders`, `mcp`, `routing`, `tracker`,
`markets`, `training`, `media`, ...), the file tools and the shell refuse KAgent's credentials and ask for its own
protected files in every mode (`agent/hooks/protect.rs`,
`hooks.md` section 5), and a coder profile with `skipPermissions` needs the owner's
confirm sentence (`coders/owner_http.rs`, S36).

## 2. The change

When `permissionMode: full`, two things change, and nothing else:

1. **The task's work runs.** A destructive call that is confined to the project folder
   of the conversation (the `project` of its session meta, S42 - a subagent inherits its
   parent's, `agent/children/run.rs`, and a child made before the folder was attached
   uses the parent's) runs without a card, for the agent and for its
   subagents alike. This covers `rm -rf *` of a build folder, overwriting project
   files, and every ordinary edit/build/run step. A shell redirect may also go to the
   scratch folder (`/tmp`): a build leaves its log there while it runs in the
   background. A command inside a command is judged like the command itself: the text of `bash -c`, a here-document or a pipe
   for a shell, `$(...)`, and what `find -exec` or `xargs` runs (section 3.1).
   A destructive call that escapes the folder still asks. A file of KAgent's own (`hooks.md` section 5) or a credential is never inside
   the folder, for a file tool and for a command, whatever folder the conversation has (the home folder, or one that holds a link to
   it): the list is asked before the folder, in the one function every arm uses (`all_under`). The name may lead there through a link,
   `..`, a `..` after a link, or be a folder above one of them (`git clean` in the home folder). So such a write shows a card in `full`
   as in every mode, and one that reads a credential or calls KAgent's own API is
   refused, whatever the mode (`token-guard.md` section 2). A call that
   asks in every mode (`full_asks`: an install, a search of the whole disk, `tools.md`
   section 5; a coder run in the owner's checkout) is never taken by this step, even when
   the rest of its line is confined: `rm -rf ./build && flatpak install x` raises the
   install's card (security review 1 of #309).
   *(Implemented 2026-12-07: `permission/full.rs`, the step in `agent/calls.rs`; D1.)*
2. **The agent may remove its own guardrails.** *(Planned; not implemented yet. Until the owner decides it, point 1 holds: a write of
   a protected file asks in `full` too, and `tests/self_test/full.rs` pins it.)* In
   `full` the agent may, without a card:
   set the protected keys through the `settings` tool (including `permissionMode`,
   `rules`, `toolOverrides` and the rest of the list of `settings_tool/keys.rs`); write
   the protected files (its own `settings.json`, `allow-list.json`, the profiles under
   `<config>/agents`, `<config>/workflows`, `<config>/coders`, the audit's own file list)
   with the file tools; and create a coder profile with `skipPermissions` without the
   confirm sentence. Everything is audited as today (the toolCall record, the change
   journal where there is an undo).

### What never changes, in any mode

- Root actions: only through the root helper's fixed operation set, always ask, never
  remembered (`priv-ops.md`).
- The token guard: the agent never reads the API token or a credential file, and never
  calls its own API: such a command is refused, never asked; the redaction stays (`token-guard.md`, `hooks/protect.rs`
  `credentials`, `protect/boundary.rs`). Full control is not a licence to read secrets.
- An outside agent (Origin::Agent) always asks; a proposal is approved only by the owner.
- Voice: a spoken confirmation is still needed for `always_ask` tools from voice, in
  every mode (`voice-control.md` section 4); the owner's own speech, never the model's
  words, answers a card.
- Telegram: destructive calls are never forwarded; a root action only with
  `allowPrivileged` (`bots.md` sections 4 and 8).
- Plan mode: a planning session still researches only, and `plan_exit` still waits for
  the owner. The owner asked to plan; the card is the point of the mode. (Decision D2
  below can flip this.)
- Read-only mode denies; a `deny` override denies.
- The owner's own routes are never permissioned: switching the mode back, on the
  screen or via `PUT /api/settings`, always works and applies at once.

## 3. Mechanics, by file

### 3.1 `crates/kagent-core/src/permission/full.rs` (new)

The confinement check, pure and tested. `project` is the canonical project folder from
the session meta, `None` when the conversation has none.

```rust
//! The confinement of a destructive call to the project folder of its conversation,
//! the extra allowance of full control (full-control.md section 2).

use std::path::{Component, Path, PathBuf};

/// `path` is the project folder or under it, with `..` and links resolved the way
/// `hooks/protect.rs` resolves them (`lexical` + `canonicalize` where it exists).
pub fn path_inside(path: &str, project: &Path) -> bool;

/// A file operation of the file tools (`write_file`, `edit_file`): its `path` is inside.
pub fn file_inside(input: &serde_json::Value, project: &Path) -> bool;

/// Everything a shell command loses is inside: the commands are those `safety::shape::line` reads, nested texts included.
pub fn command_inside(command: &str, cwd: Option<&str>, project: &Path) -> bool;
```

How `command_inside` judges (`permission/full/inside.rs`, rewritten 2026-12-27: before, only the first program of each part of the line
was judged, so `bash -c 'rm -rf ~/x'` counted as inside):

- The commands come from the scanner that also decides what is destructive, so a text that a shell runs is read as commands of its own. A
  `cd` is followed in the text it stands in; in a line with a subshell, a pipe or a background command, the commands after a `cd` must be
  inside both with and without it.
- `rm`, `mv`, `cp`, `ln`, `tee`, `truncate`, `sed -i`...: every operand and every `--option=path` is inside. `find -delete` and `-exec`: the
  folders searched, and the command it runs. `xargs rm`: only behind a `find` whose folders are inside. `git`: its folder, `-C`,
  `--git-dir` and `--work-tree`; a forced push and a command in a setting (`git -c alias.x='!...'`) never are. A redirect: the project or `/tmp`; a device is never inside but `/dev/null`, `stdout`, `stderr`, `tty`.
- A variable the line sets itself is put in place with every value it gets, and `$PWD/x` is `./x` in the folder the line is in there. Any other name built when the line runs is not inside.
- Not inside, so it asks: root, ending processes, power, packages, disks, `eval` and what the scanner cannot read surely, a shell that
  runs what nobody can read first, and a danger word given to `ssh`, `docker`, a wrapper that is not taken apart or an interpreter, in
  its words, its here-document or through a pipe.
- Not seen (known limits): the content of a script file run by its name, a build's own rules, and the file functions of an interpreter
  (`shutil.rmtree`), which are not a destructive call for the scanner either.

Unit tests (`permission/full.rs`, `permission/full/hidden_tests.rs`), each with a real `tempfile` project:
- `rm -rf *` with `cwd` = the build folder is inside; `rm -rf ~` and `rm -rf
  /home/virus` are not; `cd .. && rm -rf *` is not (the `cd` is followed).
- `make`, `cargo build`, `cmake --build .` and `./target/debug/app` with `cwd` inside
  are inside; `sudo make install` is not.
- A write to `<project>/src/main.rs` is inside; `<project>/../other` and
  `/home/virus/other` are not; a symlink inside the project that points outside is not
  (the `canonicalize` arm of `forms`).
- No project (the session has none): every destructive call is outside.

### 3.2 `crates/kagent-core/src/agent/calls.rs`

In `execute_call_from`, after the engine's decision, one step: an `Ask` that the engine
gave only because the call is destructive (or protected) becomes an `Allow` in full
control when the call is confined to the project - or when it writes a protected file
that is not a credential (guardrail removal, section 2). It never overturns a denial,
an override `ask`, a plan-mode denial, a root action or an outside agent.

```rust
// after `let reason = match self.permissions.evaluate_listed(...)`:
Decision::Ask { reason } => {
    let project = self.store.meta(session_id).await.ok().and_then(|m| m.project);
    if self.permissions.mode() == PermissionMode::Full
        && hook_ask.is_none()
        && origin == Origin::Chat
        && !call.privileged
        && (assessment.destructive || protected_write(&call))
        && confined(&call, project.as_deref())
    {
        Ok(false) // audit already records the call; nothing asks
    } else {
        ...the existing card...
    }
}
```

`confined`: for `shell` `command_inside`; for `write_file`/`edit_file`
`file_inside`; for another destructive tool (`process_signal`, ...) false. For a
protected-file write (`change.rs` marks it destructive via `protect::is_protected`),
`confined` is true when `protect::is_protected` and not `protect::is_credential` - the
path of the write, not the project, decides.

Tests (scripted model, the rig of `tests/plan_mode.rs`):
- Full + `rm -rf *` in the session's project runs, no card; the same call from a
  session without a project, or in `ask`, still raises the card.
- Full + `write_file` to `<config>/settings.json` runs (guardrails); Full +
  `write_file` to `<config>/token` is still refused by the credential gate.
- Full + `sudo rm -rf <project>` still asks (privileged).
- The audit record of the auto-allowed call exists with status `ok`.

### 3.3 `crates/kagentd/src/settings_tool.rs` and `keys.rs`

`SettingsHost` gains `fn full_control(&self) -> bool` (the daemon's host reads the
engine's mode). In `check_changes`, a protected key is refused only when
`!host.full_control()`; the other checks (unknown key, group of settings, `vision.images`
one-way rule) stay as they are. The tool's assessment does not change: a `set` of
protected keys no longer raises the `always_ask` card in full (the engine allows
`always_ask` from chat in full already), and in every other mode it asks as before.

Tests (`settings_tool` unit tests): protected key refused in `ask` and `trusted`, applied
in `full`; unknown key refused in `full` too; the applied change shows in the result and
is audited.

### 3.4 `crates/kagentd/src/coders/owner_http.rs`

The `confirmSkip` sentence (S36) is required only when the mode is not `full`: in full
the owner has already said the agent may remove its guardrails, and the profile is
audited like any other change. Everything else about profiles stays (validation, the
tool's own permission checks the profile does not skip, `coders.md` section 5).

Test: `PUT` of a profile with `skipPermissions: true` without the sentence fails in
`ask` (existing test) and succeeds in `full`.

### 3.5 The allow list

`allow-list.json` is one of the protected files, so section 3.2 already lets the agent
rewrite it in full with the file tools, as raw JSON. That is accepted on purpose (it is
a guardrail the owner allowed to be removed); the store's existing damaged-file handling
moves a file that does not parse aside, and the owner's validated route
`PUT /api/allow-list` stays the way to add entries in every other mode. No code change.

## 4. Wire-through checklist (the quality bar)

- The reason an auto-allowed destructive call logs (`tracing`) says
  "full control: confined to the project" so the audit trail and the logs explain why
  no card appeared.
- The `settings` tool's description text and the mode docs (this file, `README.md`
  "How safety works") say plainly that in `full` the agent may change its own
  guardrails; the README sentence "Per-tool rules (allow, ask, deny) apply on top"
  gains "and the agent may change them" for `full`.
- `docs/specs/config.md` section 2: the note on `permissionMode` gains one line.

## 5. Scenarios for the owner

1. Mode `full`, a conversation attached to a project: the agent edits files, runs the
   build, deletes and rebuilds `build/`, and starts the built app - no cards; the
   Changes and Audit views show every call; a root package install still asks.
2. The same conversation runs a subagent (`agent_run`) in the project folder: its
   edits and builds run without cards.
3. The agent is asked to widen its own rules ("never ask me about this project again"):
   `settings` set `rules` / `toolOverrides` applies without a card.
4. Switch the mode back to `ask` on the screen: from that moment every mutating call
   asks again, rules included.
5. In `full`, the agent tries to read `~/.config/kagent/token`, with `read_file` or with `cat`: refused, in every mode, and no card
   appears.
6. Voice: in `full`, a spoken `always_ask` call (terminal) still asks out loud.

## 6. Decisions the owner confirms

- **D1** (recommended: yes): a destructive command confined to the project runs in
  `full` without a card. The risk: `rm -rf` of the project itself is then the agent's to
  make; the mitigation is the project's own git, and the audit log.
- **D2** (recommended: keep): `plan_exit` still waits for the owner even in `full`.
  If the owner wants plan approvals automatic in `full`, flip this in `plan.rs`
  (`PlanExit::call` skips the card and approves when the mode is `full`).
- **D3** (recommended: yes): guardrail removal includes the raw file tools on KAgent's
  own protected files (settings.json, profiles, allow-list). If the owner prefers the
  validated `settings` tool to be the only path, keep `settings.json` and
  `allow-list.json` asking in section 3.2.

## 7. Order of work

1. `permission/full.rs` + its tests (pure, no daemon).
2. `calls.rs` wiring + the scripted-model tests of section 3.2.
3. The `settings` tool's `full_control` + tests.
4. `coders/owner_http.rs` + tests.
5. Docs (this file stays the spec; README and config.md one-liners).
6. Run the scenarios of section 5 with the daemon, then the gated Ollama scenario
   (`KAGENT_IT=1`) since the loop and the prompt are touched.
