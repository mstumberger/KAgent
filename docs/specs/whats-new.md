# What is new: a list made from entry files, shown in Settings and answered from a file

Status: v0.0.3, part 9 of the factory flow (`factory.md` section 2, plan D.4). KAgent knows what is new in itself, and the owner has a
user guide (`docs/GUIDE.md`, section 6).

## 1. The wish

"What is new in KAgent?", "what can you do now?" and "kaj je novega?" are answered from a list that ships with KAgent, in chat and by
voice. Not from a web search and not from the model's memory, which is older than the build. The list says which version it speaks of, and
what it does not hold is "not in my list".

## 2. The source: entry files in `docs/whats-new/`

The list is made from files that people write, never from the history. The history cannot be the source: master is squash-merged, so a
branch sees many subjects where master later sees one, and the same refs would give two lists.

- `docs/whats-new/<version>/version.json`: `{version, summaries, lines}`. `summaries` is a list of `{area, text}` (one or two sentences per
  area). `lines` is a list of `{area, text, notTried}`: the plain sentences of what is new that has no entry of its own yet (the lines of the
  first list, kept as they were). The newest version is the one with the highest number.
- `docs/whats-new/<version>/<id>.json`: ONE feature: `{area, title, text, steps, pictures, notTried}`. The id is the file name (`^[a-z0-9-]{1,48}$`,
  not `version`); it is not a field. `deny_unknown_fields` holds here too: an unknown key fails.
- Generated from them, by `python3 scripts/whats-new.py` (no model, no network, no clock, no history; the same files give the same bytes):
  `docs/whats-new/list.json` (what the daemon embeds, section 7), `docs/WHATS-NEW.md` and `skills/whats-new/SKILL.md`. They are never edited by hand
  (`--check` fails on a difference).
- `docs/WHATS-NEW.md` has the shape of the first list: a title, one line saying which version it is for and what "not tried for real yet"
  means, then one section per area in a fixed order (Voice, Chat and conversations, Models and providers, Tickets and the desk, Workflows
  and coding agents, Window and look, Settings and safety, The machine, Network, Time, calendar and markets, Other programs, More): the
  summary, then the features as "Title: text" (by id), then the lines. The newest version is the one the file speaks of.
- One plain sentence per entry, for the owner and not for a programmer: no commit hash, file name, path, branch name, tool name in code form or
  stage code (S40, W2) in it. `offenders()` of the script is the check. A feature title is at most 60 characters, its text 300, a step 120, a
  line 400; 1 to 6 steps; 0 to 3 pictures.
- Not verified: an entry or line with `notTried: true` is written with "(not tried for real yet)" at its end. That is the only wording for it.
- Untrusted by rule (security): the files are repository text, still DATA. Every string of an entry is refused when it holds: a backtick, a
  control or invisible character (C0, DEL, C1, soft hyphen, zero width, bidi marks and overrides, line and paragraph separators, tag characters: one table of code point ranges), `<`, `http` (any remote address), `![`, a line that starts with `::` (a widget directive), the em dash, or a word that
  fails `offenders()`. A picture is only a name `^[a-z0-9-]{1,64}$` that starts with the feature's id; the file is
  `web/public/whats-new/<name>.png` and must exist, and a picture no entry names is an error. The generator refuses all of this, the daemon
  refuses the structural part again when it reads the embedded list (section 7), and the page checks it a third time (section 7.3).
- `docs/whats-new/<version>/no-entry/<name>.txt`: one plain sentence saying why a branch adds nothing a user sees (section 8.1); not part of the list.
- `scripts/whats-new.py --draft --base <ref>` is the old history reading, kept as a helper: it prints proposed lines from the commit subjects
  and the "Built:" lines of `docs/TODO.md` (and `docs/whats-new-corrections.json` still shapes them) and WRITES NOTHING. The owner or an agent
  turns what is useful into an entry.

## 3. The corrections: `docs/whats-new-corrections.json`

Used by `--draft` only (its keys and failures are unchanged: `version`, `summary`, `skip`, `words`, `area`, `todo`, `group`, `merge`). A
correction that names a subject that is gone fails `--draft`, nothing else. The version of the list is the one of `version.json`.

## 4. Answered from the file

- The skill `whats-new` ships with the daemon in the bundled skills folder (`skills/whats-new/SKILL.md`, found the way the other bundled
  skills are: next to the binary, else `/usr/share/kagent/skills`). The script writes it with the same text as `docs/WHATS-NEW.md`
  under a few lines of instruction; a test keeps the two equal.
- Its description is its short index in the skills index of the prompt (`skills.md` section 4): the version, the trigger words in
  English and Slovenian and the list of areas. It stays far under `skills.indexBudgetChars`. `load_skill` with that name gives the
  whole list; a skill is data like any other, and the owner can switch it off in Settings -> Skills.
- The prompt names the skill in one working rule while `load_skill` is offered: these questions are answered from `load_skill
  whats-new`, the answer names the version, and what the list does not hold is "not in my list". It is guidance (a question cannot be
  told apart by code); what is enforced is that the text is the file's and that the web tools are not part of the skill.
- A scripted model that is asked "what is new" in English and in Slovenian, and loads the skill, receives the file's content and calls no
  web tool; the test asserts both.

## 5. Checks

`scripts/test-whats-new.py` (no network, no model): an entry with an unknown key, an id that is not the file name, an unknown area, a word
that fails `offenders()`, a `::` line, `http`, `<`, `![`, a backtick, a missing picture, an unreferenced picture or a picture of another
feature fails; two runs give the same bytes; `--check` fails on a stale file and prints the command to run; the branch rule (section 8) in
temporary git repositories; the migrated `docs/WHATS-NEW.md` keeps every line of the first list; the skill holds the file's text; and every
link and image of `docs/GUIDE.md`, `docs/WHATS-NEW.md` and `README.md` exists. The command to keep the files current is in `AGENTS.md`.

## 6. The user guide: `docs/GUIDE.md`

By task, short, for someone who does not program: "ask for work by voice", "give a job to Claude Code", "look at the plan and say go",
"see what runs", and so on, each step checked against the page or the code. What is off by default says so and how to turn it on. The
screenshots are the ones of `docs/images`, made by `scripts/take-screenshots.py` against the mock, never the owner's data. It is linked
from `README.md` and from Settings -> About.

## 7. The view: Settings -> What's new (v0.0.3, 2026-12-19)

### 7.1 Where and how it opens

A Settings section `whats-new` ("What's new"), group General, under the parent About, right after About (`ui-settings.md` section 26). Not a main tab (`ui-settings.md`
section 8). It opens at `/settings/whats-new`, from a link in About ("What's new in v0.0.3"), from the toast of 7.4 and by `ui show
settings/whats-new` (so by voice too). `about` and `whats-new` are both in the `ui` tool's list of sections (30 ids become 32; `about` was
missing, so `ui show settings/about` was dropped).

### 7.2 The route and the list

`GET /api/whats-new` (the owner's bearer token, read-only, always 200; `api.md` section 32). The daemon embeds `docs/whats-new/list.json` with
`include_str!`, so the list always belongs to the binary that serves it, `install.sh` needs no change and the release hash covers it. camelCase,
`rename_all` and `deny_unknown_fields` on every struct:

```
WhatsNew { installed: String, versions: Vec<Version> }   // newest first; installed = versions[0].version
Version  { version: String, summaries: Vec<Summary>, features: Vec<Feature>, lines: Vec<Line> }
Summary  { area: String, text: String }
Feature  { id: String, area: String, title: String, text: String, steps: Vec<String>, pictures: Vec<String>, notTried: bool }
Line     { area: String, text: String, notTried: bool }
```

`/api/state` has `whatsNew: "v0.0.3"` (the installed version). The version of `Cargo.toml` is left alone: `installed` is the newest version of
the list. Reading the list refuses a list that is not newest first, an `installed` that is not `versions[0]`, an unknown field, and the structural rules of
section 2 (the one table of refused text: backtick, control and invisible characters, `<`, `http`, `![`, `](`, a `::` start, the em dash, the
length limits, the picture names and the id prefix). The daemon NEVER answers an error for the embedded list: a list that does not read at
start is served as an empty one (`{installed: "", versions: []}`, `whatsNew: null`), with one line in the log, and the page says there is
nothing to show. A cargo test parses the real embedded list, so such a build does not pass the gate. Every picture of the shipped list exists
in `web/public/whats-new` (a test).

The refused text is ONE table, held three times: `scripts/whats_new_entries.py` (`hostile`, `REFUSED_RANGES`), `whats_new::refusal` and the page's
`isPlain`. `scripts/fixtures/whats-new-hostile.json` lists strings that are refused and strings that are not (boundaries of every range
included), and a test of each language walks the same file (`test-whats-new-entries.py`, `whats_new::tests`, `test-whats-new-web.py`), so
the three cannot drift. The plain-words check (`offenders()`) is the generator's alone.

### 7.3 The page

Versions newest first, each with a header (the version, and the badge "Installed" on `installed`). Features by area, each a card: the
title, the text, the numbered steps, the pictures (lazy, a click enlarges). Then "Also in this version": the `lines` by area, with "not
tried for real yet" where `notTried`. Security: the text and the steps go through the page's `isPlain()` first, which mirrors the
daemon's structural rule; a string that fails is shown as plain text (never through the markdown renderer, which would draw a link or a
widget). An `<img>` is drawn only for `/whats-new/<valid name>.png`; the CSP (`img-src 'self'`) blocks a remote address anyway. The page
holds no iframe and no remote link.

### 7.4 The notice

`web/src/whatsNewNotice.ts` compares `whatsNew` of `/api/state` with the `localStorage` key `kagent.whatsNew.seen`: no key stored means
the version is saved silently and no toast shows (a fresh profile and the suites stay quiet); a different version shows ONE toast "KAgent
v0.0.3 is installed" with the button "See what's new" and then saves it; the same version or a missing field does nothing.

### 7.5 Checks

`cargo test -p kagentd whats_new::` (the shipped list parses, newest first, `installed`, an unknown field, hostile text and bad picture
names refused, every picture exists, 200 with the token and 401 without, `/api/state` has `whatsNew`) and `scripts/test-whats-new-web.py`
(the page opens from About, the order, the badge, the cards and steps, pictures drawn, a hostile entry served by the mock shows as text with
no iframe, remote link or outside image, no toast without a key, one toast on a different version and none after a reload, `ui show`,
the registry ids equal the daemon's list, dark and light at 1200x820 and 700x500 with no page error).

## 8. The gate keeps the list current

A new step `whats-new` of `scripts/gate.sh` (after `silenced`; `factory.md` section 11.2) runs `python3 scripts/whats-new.py --check --base
$BASE` and `python3 scripts/test-whats-new.py`, `test-whats-new-entries.py` and `test-whats-new-shipped.py` (each under 400 lines). `--check` does three things:

1. It builds the three files in memory from the entries and compares them with the committed ones; a difference fails with "run python3
   scripts/whats-new.py and commit".
2. It validates every entry (section 2), the pictures (every one named exists, none is unnamed) and the budget (at most 60 pictures, one per feature of a version with a surface in the page, each at
   most 110 KB, the folder at most 2.0 MB). Why 60 (raised from 30 on 2026-12-24): a version has about 50 features and the showcase gives each one picture; the bytes stay at 2.0 MB, so a picture is about 50 KB.
3. The branch rule (below).

### 8.1 The branch rule

`--check --base REF` first finds the fork point, `git merge-base REF HEAD`: the rule looks at that commit and never at the moving tip of REF
(a tip that gained an entry or a regenerated list after the branch left it cannot satisfy the rule). When no fork point is found (a shallow
clone, a ref that is not an ancestor, a ref that does not exist) the check FAILS with "no common ancestor ... pass --base with a commit this
branch grew from". It never passes for lack of a base.

- A commit subject is a feature unless this repository's own forms say it is not: a prefix in `SKIPPED_PREFIXES` (Docs, Spec, Specs, Tests, Web
  tests, TODO, Milestone, Merge fixes, Chooser test, Build, Licence, Core, S40) or Gate, Review or Hygiene; a rest that starts with spec
  (also "spec for ...", "spec corrections ..."), docs, tests, TODO or milestone, alone or joined ("tests and docs after the second
  review", "TODO and milestone", "docs and TODO", "tests, docs and TODO for K5"); a `Revert "..."` subject; a subject with no prefix.
- A fix is NOT recognised from its words: this repository writes fixes in no one form ("Media jobs: a job's lock lives as long as anyone
  holds it"). A branch of fixes says so with ONE explicit opt-out: the file `docs/whats-new/<version>/no-entry/<name>.txt` holding one plain
  sentence (one line, at most 200 characters, checked like every other text, section 2) that says why the branch adds nothing a user sees. The
  generator ignores that folder for the list. The gate line then says "no entry: <the sentence>", so the sentence is in the evidence of the pull
  request.
- A branch with a feature subject passes only when it ADDS or CHANGES an entry file `docs/whats-new/<version>/<id>.json` or adds a no-entry
  file in the range fork point to HEAD plus the working tree (untracked files count, so a run before the commit passes; a gate run on a dirty
  tree can pass while the commit lacks the file: commit it). A regenerated `list.json` or `WHATS-NEW.md`, or a change of `version.json`, never counts.
- A stacked branch: the gate passes its own `--base` through to the check. For a branch above another feature branch the orchestrator gives the
  tip of the branch below (`scripts/gate.sh --base <tip of the lower branch>`), so the lower branch's entry does not count for the upper one;
  with the default base (master's fork point) a stack counts every entry of the range. The command of `AGENTS.md` is the gate.

Squash-safe: on master after a merge the fork point is `HEAD` when master is the base, so rule 3 has no commit to look at, and entries are
files, which a squash does not change.

Branches that were opened before this one: the rule applies only to a tree that holds `docs/whats-new/`, which is every branch from this one
upward. A feature branch stacked above this one carries its own entry file (a new `docs/whats-new/<version>/<id>.json`, its pictures and the
three generated files made by running the generator). A tree without the folder is never half checked: `--check` says "no docs/whats-new in
this tree: nothing to check" and passes, and so does the gate's step; a tree with the folder but without one of the scripts fails with that
reason. A conflict in a generated file between two branches is fixed by running the generator again, never by hand.

## 9. The showcase: one picture per feature

The pictures of the entries are real renders of the real page against the mock, with invented data (a stand-in of the daemon, a temporary
home, never the owner's data and never port 7878). One command makes them, from the scenes in `scripts/showcase/` (one small `scene(...)`
per picture, in the file of its area; a scene may borrow the answers of a UI suite):

    (cd web && npx vite build --outDir <a temporary folder>)
    KAGENT_DIST=<that folder> KAGENT_SHOTS=<id>-1 python3 scripts/take-screenshots.py --showcase

`KAGENT_SHOTS` takes one or more picture names (comma separated); without it every scene runs. Another run beside a gate sets its own
`KAGENT_TEST_PORT` and `KAGENT_TEST_CDP`. A feature's builder does three things: adds a scene named `<entry id>-<n>`, runs the command, and
names the picture in the entry (`"pictures": ["<entry id>-1"]`) before running `python3 scripts/whats-new.py`. A picture is 1000x680, 256
colours, at most 110 KB (about 50 KB in practice). A feature with no surface in the page (a daemon-only change, a tool only a model calls,
sound, the Plasma widget) gets no picture and is not faked: `scripts/test-whats-new-shipped.py` and the budget of section 8 hold the rest.

## 10. The live walk: `scripts/test-whats-new-live.py`

The page suites run the page against a mock of the API. The live walk runs the real daemon: a THROWAWAY `kagentd` built from this tree
(a debug build, because the test seams exist only there), with a temporary `KAGENT_HOME`, its own port (7931, never 7878), the fresh
`web/dist` served by it, and a headless Chrome with a muted fake microphone. Everything a feature needs from outside is a fake: the model
is a scripted provider of the OpenAI chat format on loopback, the live voice model is the fake Gemini of the voice suite, programs are
fakes written to the temporary folder, proxies point at a closed port so nothing leaves the machine.

The rule: EVERY entry file of the newest version has a walk, or one stated reason why it cannot be walked live. The script fails when an
entry has neither, or when a walk names an entry that does not exist, so a new feature cannot be forgotten.

- A walk does the entry's happy flow the way a user would (the real page, a real chat turn, the real settings card) and asserts what the
  entry says the user gets.
- "not walkable live": the feature needs real hardware, a real account, root or another program that no fake can stand in for. The walk
  still checks the nearest thing (usually that its page or card renders and saves against the real daemon), and the table says both.
- A walk that fails because the daemon or the page does not do what the entry says stays a failing walk. It is never weakened.

`python3 scripts/test-whats-new-live.py [--only id,id] [--shots DIR] [--keep-home]` prints a table (entry id, area, result, one line why)
and exits 1 on any fail. Screenshots of the end state of each walk go to a temporary folder, or to `--shots DIR`. It builds nothing: build
`target/debug/kagentd` and `web/dist` first. The walks are in `scripts/whats_new_live/`, one file per area.
