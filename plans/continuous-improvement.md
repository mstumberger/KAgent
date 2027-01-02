# Continuous improvement

The living roadmap of the nightly improvement runs (branches `daily-improve/*`, one pull request per run). Each run ticks what it did,
re-orders the rest and adds what it found. This file sits in the git-ignored `plans/` folder and is added by name (`git add -f`).
Items marked PROPOSAL need the owner's yes before anything is built or published; nothing here is a promise.

Areas: (a) product, (b) look, (c) offering. A run picks the top open item of the area that had the longest rest.

## Done

- [x] 2027-01-01 (c, b) README for v0.0.3: the overview grouped by what a user gets, requirements and first start without the
  Ollama-only and Gemini-only claims, three more screenshots (Settings Voice, a ticket's plan, Runs), a Status that names v0.0.3;
  CONTRIBUTING names the gate.
- [x] 2027-01-01, second run (a) Preflight: `scripts/preflight.sh` says what a machine is missing before the build and the first
  start, and only looks (spec `docs/specs/preflight.md`, a suite of 31 checks in the gate, a sentence in the README, an entry in
  what is new). Was item 4. With it the one stale pointer left of item 2 (`docs/TODO.md`; `AGENTS.md` was already right on master).

- [x] 2027-01-02, first run (b) README pictures of the views that had none: the ticket board, Time, Alerts, System (Health check and
  Disk), Network and Settings -> Security checks (`scripts/take-screenshots.py --views`, scenes in `scripts/readme_views.py`,
  against the stand-in, no daemon build needed); two of them in the guide. Was item 1. The plain Security view (two cards of
  buttons) got no picture: Security checks and Network show more. Found on the way: the showcase of Settings -> What's new did not
  start any more (item 1 below).

## Next, in order

1. (a) The showcase (`take-screenshots.py --showcase`) is behind the window. The run of 2027-01-02 made it start again (five
   suites it borrows from were split and their names moved) and repaired the Network, Security checks and Disk scenes; 12 scenes
   still fail against the window of today: voice-speech-services-1, routes-1, local-models-ocr-1, llama-models-1, llama-setup-1,
   llama-migrate-1, telegram-unanswered-1 (Settings pages were split into sub-pages) and llama-callers-1, self-queue-1,
   runs-steering-1, pushed-rung-1, pr-readiness-1 (a new route without a stand-in answer: `/api/disk/model-dupes`,
   `/api/desk/queue`, `/api/evalsets`). Repair them, take the pictures again, and add a gate suite that imports every scene file
   so a split cannot break it unseen.
2. DONE (second run of 2027-01-01). (a) Stale pointers in the instructions: `AGENTS.md` still says the stages are on the `v0.0.2` branch and that the current
   milestone is `docs/milestones/v0.0.2.md`; `docs/TODO.md` opens with the same pointer. Correct both (the owner's rules file, so a
   small, separate pull request).
3. (c) A one-page "Why KAgent" in `docs/`: who it is for, what it does that a chat window with a shell does not (approval cards,
   undo, the audit log, the root helper), and what it does not do. Facts from the specs only.
4. DONE (second run of 2027-01-01, as `scripts/preflight.sh`). (a) First start: the README's build block is five commands and several optional scripts. One `scripts/first-start.sh --check`
   that only reports what is missing (Rust, pnpm, a browser, a keyring) before the build, changing nothing.
5. (b) Empty states: walk every view with an empty store (no conversations, tickets, runs, alerts) in the mocked window and make
   each one say what the view is for and what the first step is. Needs a web suite per view touched.
6. (a) README claims as a check: a small test that every view and Settings page the README and the guide name exists in the
   window's router, so the pages cannot drift again without the gate saying so.
7. (c) The guide's part 11 ("More of what is new, step by step") is about 220 lines in one part: split it by area with a short
   list of contents on top.
8. (a) Accessibility pass of the window: keyboard reach of the side menu and the approval card, focus rings, labels of icon
   buttons; a suite that tabs through the approval card.

## Ideas, not ordered

- (b) A strip of three stills on top of the README: ask, approve, undo.
- (a) `kagentd doctor`: one command that says why voice, the root helper or a local model does not work, from the same checks
  the System page uses.
- (a) Preflight, what is left: the window program's needs (the GTK and WebKit development packages, `docs/WINDOW.md`) as notes;
  the fast gate does not run `test-preflight.sh` when only `scripts/preflight.sh` changed (the whole gate does): teach `touched()`
  of `gate_suites.py` that a shell suite belongs to the script it names.
- (a) Security hardening ideas go here as proposals only, never as changes by a nightly run.
- (c) PROPOSAL: packages (a `.deb`, an AUR recipe) so that a first-time visitor does not need Rust and pnpm. Releasing is the
  owner's; a run could only prepare the recipe and a dry build.
- (c) PROPOSAL: a public page for the project (what it is, screenshots, the guide). Where it is hosted and what it says about
  price or support is the owner's decision; no draft copy exists yet.
- (c) PROPOSAL: what KAgent could offer beyond the free program (a set-up service, supported builds, team use of tickets and
  workflows). Ideas only: no users, numbers or prices are known to these runs.

## Notes for the next run

- 2027-01-02: the gate's clippy step fails on master itself (481e77465) with two findings that are not in `scripts/gate-known.txt`:
  `crates/kagentd/src/goal/mod.rs:262` (`and_then(|_| next)`, clippy asks for `and(next)`) and
  `crates/kagentd/src/secret_request/run.rs:77` (a complex return type). The pictures run left them alone (not its theme, and the
  second is in security work) and ran the gate with `--without clippy`. Fix both at the cause first, as a small pull request of its own.

- The repository has no CI workflows (`.github/` holds only the templates), so a pull request has no checks and no preview
  deployment. The gate on the machine is the check. Setting up CI or previews is the owner's decision (it changes what runs on
  GitHub); until then every run reports "no preview".
- The main checkout stays on whatever branch the owner left it on; runs work in the local, git-ignored `.worktrees/` folder.
