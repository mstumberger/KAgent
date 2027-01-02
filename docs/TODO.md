# TODO

Everything planned for KAgent that is not part of the current milestone
(`docs/milestones/v0.0.3.md`). One list; the order inside a section is the planned
order, the sections are not. Nothing here is started. The owner decides what goes
into the next milestone.

## The agent loop

Small changes to how the agent itself works, from the sessions of 2026-11-27. The
first three are done first.

- [x] Enforce, do not instruct: every "never" and "always" about an action in the
  system prompt and the voice instructions becomes a check in the daemon; the prompt
  only explains what the check does.
- [x] Tool results as messages to the model: each tool's results say what happened,
  what did not, and what to do next; an error is never worded as an empty result, and
  a result never reads as success before the effect exists.
- [x] Notes from the daemon into a running turn: the owner changed a setting or the
  Brain, a newer owner message replaces the current task, a file changed since it was
  read, the todo list has open items.
- [x] Fewer tools in front of the model: a small core set always declared, the rest
  listed by name with one line each and loaded on request; enforced at execution.
- [x] Long work lives on disk: a long turn keeps its task state in a file it re-reads
  after compaction or a restart.
- [x] A fixed template for a worker's brief: goal, what done means, constraints, what
  to return.
- [x] Recorded sessions as tests: a real transcript is replayed against a scripted
  model as a regression test.
- [x] Swap per process (D1 of the review of the export folder): "what is using swap" is answered from each process's own swap (`/proc`), grouped by program with its memory beside it
  (`process_list` `view: swap`); the health check names "idle pages in swap while memory is free" and offers nothing that needs root (`specs/health.md` 4.1).
- [x] An export says what it is (D2): date, session, voice or chat, the model, KAgent's version; the `sessions` description names the real path; the exports folder is export only, never read, never swept.
- [x] The checks of a voice session as tests (D3, local): a bare "Ok." starts no tool, a vague question after a failure is about the failure (both enforced, `specs/agent-loop.md` H); success before the effect stays
  guidance; an invented conversation replayed with the scripted model, and `KAGENT_IT_SESSION=<file>` for the owner's real export (counts and shapes only).
- [x] Voice checks from that session (D5): a Latin-script noise fragment, a line that is half noise, the window named before typing, the vocabulary with `KAgent`, `kagentd` and `Claude Code`, the root helper
  command with the daemon's full path.
  Not built: a check with a live voice session.
- [x] The 40 request stop (#297): a chat turn of a weak model searched for 40 requests (no identical call, nothing changed) and ended with
  narration and "stopped after 40 model requests (max iterations)". The model is now told at three quarters of the limit how many
  requests are left; an empty answer at the limit is asked again once with why (its own retry, not the turn's); the daemon adds its
  account (what ran, what failed, what is open) as the turn's last answer, also after two empty answers (`specs/context.md` section 5).
  Built: `agent/limit.rs`, `tests/limit_loop.rs` (scripted model).
  Built: work the owner stopped stays stopped: only the owner's Stop or stop-all pauses (a time limit, a parent, a deletion do not), kept
  in `lastTurn.paused` (survives a restart); after it the owner's small talk ("sup", "hey", "zivjo") and every turn that is not the
  owner's (a report, a task prompt) are words only with the pause note; anything else the owner says gets tools and the note and ends it;
  a queued owner message is judged again (`specs/agent-loop.md` H.2a; `unasked/small_talk.rs`, `agent/paused.rs`, `tests/paused_loop.rs`).
  The chat no longer says "No answer" over an answer: a turn stopped at the limit reads "Stopped: 40 model requests (the limit)" with
  "Continue", which goes on with a fresh budget (`api.md` section 21, `scripts/test-loop-web.py`). Pipeline voice and Telegram say one
  short line at the limit instead of the account. Refused calls count as refused in the account.
  Not verified: the real model (nemotron over NVIDIA) on a long turn and on a greeting after a Stop; pipeline voice and Telegram at the
  limit on the real channels (unit tests only); the live voice bridge has no pause (only H.1/H.2 there); the greeting list is small and
  explicit, so other greetings get tools with the paused note; a Stop leaves the conversation's subagents and background tasks running
  (their reports are now words only).
- [x] Conduct with a weak model (#309): a small free model made 51 requests in 4 minutes with one sentence of text, ran a window
  program nine times as `timeout N <program>`, installed and searched the whole disk without a card in `full`, and went back to that
  after two messages of the owner. Built: the shell answers a program the time limit or `timeout` killed with the way to leave it
  running (`background: true`, or `open`), and the prompt says it in one line (`tools/shell_hint.rs`); an install (every package
  manager, `platform/installs.rs`) and a search of the whole disk (`safety/wide_search.rs`) ask in every mode with the package or the
  reason on the card, and are never allow-listable (classes J and K); after 8 silent rounds (`silentRounds`, Settings -> Tools ->
  Limits) the daemon asks for one or two sentences; a new message of the owner is read after the task note and outranks the goal (a
  short note when the copy carried names an older request); the `owner` note comes last; a fourth identical call with the same kind
  of result in a turn is not run (`agent/conduct.rs`; `specs/agent-loop.md` section I, `specs/tools.md` section 5). Built after
  security review 1: installs next to a confined change, behind wrappers, options or substitutions, typed into a terminal, never from
  Telegram; the fourth call keyed on the exact call and output; daemon words marked in tool results; `ui voice_start` asks every
  time, only where the owner is (`voice-control.md` section 4.1). Built after security review 2: daemon notes carry a mark per
  conversation and imitations are flagged in front, data never rewritten (`agent-loop.md` I.6, `context.md` 4.10); literal text fed
  to a shell, typed pieces, more wrappers and upgrades; no card for a project's own environment, `run`, shallow listings. Built after
  security review 3: the environment is the conversation's project's; built text, `$'...'` and input redirects ask; typed pieces kept
  until Enter; only the owner's words marked; the mark never leaves the conversation.
  Not verified: a real weak model (nemotron over NVIDIA) on the same task; a card for an install on the real page; the parse is a
  guard, not a sandbox (`eval`, a variable as the program, or a script that installs are not seen).
- [ ] D4 Interface elements with positions (a measurement first): how many buttons and fields of the owner's programs the accessibility tree names; decided after the numbers.
  Built: the measurement kit (`scripts/a11y-count.py`, `specs/vision.md` section 9): the count of named elements and of elements with a box per role in the accessibility tree of five programs, counts only, never a name, a text or a value. Not verified: a run on the real accessibility bus (the owner's: `python3 -I scripts/a11y-count.py --apps konsole,brave,idea,signal,dolphin --out plans/facts-a11y.md`, needs `python3-gi` and `gir1.2-atspi-2.0`); the numbers decide D4.
- [x] A list of tickets per project (key, state, priority, notes), beside the
  conversation's working todo list; "add to the todo" goes there; the board shows it
  as the project's backlog.
  Built: the store, `/api/tickets`, the tool `tickets` and the Tickets view (list, board, Mine now, detail pane) (v0.0.3, `specs/tickets.md`).
- [ ] Footprint: a hidden window is closed, scans follow package changes, helper
  programs become file reads, idle timers stretch, old data is pruned by settings;
  workers run in their own systemd scopes.
  Built: R1 to R3, the spawn counter, `doctor --self`, the budget test, the setuid walk by inputs, a staggered start, the unit's limits on a click and file reads instead of helper programs (v0.0.3, `specs/footprint.md`); the window (R4) and voice in the daemon (R6) are open.
  Built: R5, every store has a cap and a sweep that keeps to it (the audit log is sealed, never trimmed), local models are let go after idle (keep-alive, the unload told apart from another program's use), and on battery the background work slows down, with the state and a Sweep now button on System (v0.0.3, `specs/footprint.md` section 7). Also built: the Settings form for the `footprint` keys (Desktop and apps, `ui-settings.md` section 14b). Also built: the screen watch asks before it starts on battery.
  Built: R4, a hidden window's browser is closed (default at once, `footprint.windowKeepWarm` keeps the old way) and reopened where it was, one profile (`widget-profile` retired), the plan's six memory flags, an idle page that stops its timers and catches up, a desktop notice for a card that waits with no window (with "Open" and "Deny" where the notification server shows buttons, never "Allow": `notices.md` section 7, A-notify, 2026-12-16; only the server's own bus name presses a button, a hung server gets the plain notice; not verified on the real desktop and session bus), and the corner guard that no longer scans the X windows every second (v0.0.3, `specs/footprint.md` section 8). Open: the owner's check of memory and reopen time on the real desktop. The window keys have their form (Desktop and apps, `ui-settings.md` section 14b).
  Built: R6, voice audio in the daemon: `voice.audio = daemon` makes the daemon record the microphone and play the answer through `pw-record` and `pw-play`, with PipeWire's echo cancel loaded for the session (half duplex without it), so a hidden window is closed even during a call; only the owner's own start (the Listen button, the tray, listen on start) opens the microphone and `ui voice_start` is gone (v0.0.3, `specs/voice-audio.md`). Not verified: a real microphone, speakers, PipeWire and notification server (fake programs only); the default stays `page` until the owner's checklist in `voice-audio.md` section 9 passes.
- [x] A Disk page (a usage treemap and the largest files) with an optional, itemised
  cleanup: KAgent's own files, system and developer caches, crash dumps, Docker,
  unused models and virtual machines, old large files.
  Built: the Disk tab of System, the file systems, a usage treemap of the home folder and `health {action: "disk"}`, with the health groups that free space as the cleanup (v0.0.3, `specs/health.md` section 7); and the five cleanup groups under it (developer caches, Docker and Podman, models, virtual machines listed only, old large files to the trash): listed on the owner's press, ticked item by item, confirmed with the count and the total, measured again after (`specs/health.md` sections 7.1 to 7.6). Open: a recording of each CLI's output (the fixtures are from documentation), a real removal on the owner's machine. Also built: the Flatpak and snap leftovers as a group, and old kernels (`disk:kernels`, A-kernels, 2026-12-16: apt and dnf by package listing, pacman by unowned module folders; the running kernel and the newest of each flavour are never listed, and with the running kernel unknown the list is not available; commands shown, never run; the apt sample is recorded, dnf and pacman are from documentation, not recorded).

## Features

- [ ] Workers and workflows, with KAgent's own subagents in the three roles (planner,
  implementer, reviewer): the planner's tasks are implemented and reviewed in rounds
  (three, then the owner decides); workers and the orchestrator can ask and answer;
  a run parks on a usage limit and continues after the reset; a "Work" view (the
  board) shows projects, runs, tasks and the running and ended workers; a run that
  ends or needs the owner is announced on Telegram, the desktop, by voice and in
  the morning report.
  Built: W1 to W3 (`docs/specs/workflows.md`): the engine, tools, API, mailbox and the Runs board with KAgent's own subagents; W4: a step may be a coding agent (`kind: coder`, the shipped `implement-review-coder`, its progress on the board's worker card); W6: Settings -> Workflows (list, duplicate, the step form, delete) and a schedule per definition that starts a run (a task of kind `workflow`); W5: a task parks on a usage limit (a coder's words, the route book's `out` for a subagent) and goes on after the reset, on Continue or never, and a task that changes code works in its own git worktree and branch with the run's report as a stack (`workflows.md` section 13); the planner parks on a usage limit too (`workflows.md` section 13.13); the morning report names the runs that ended or wait for the owner and the unanswered cards (`calendar.md` section 6 item 5, `workflows.md` section 24); `do: push` and `do: pull_request` are built by A-push (below, under Coding agents) (the Telegram announcement is built, `bots.md` section 12; a step's `fallback` is a `route::<name>`). Built (A-spoken, 2026-12-16): the spoken announcement of a build's end is the outcome of `factory.md` section 6, told in live and in pipeline voice; pipeline voice reads the morning report with its runs to its end (`calendar.md` section 6). Not verified: a real speaker and a real provider. Built; not verified against a real service: the Telegram announcement. The planner on a small local model: 10 of 10 valid plans (an ask guard, a worked example, a tolerant reader, one constrained repair pass); Also built: the request counter per run (`workflow/count.rs`) and the JSON schema switch of the model dialog. Also built (A-cost, 2026-12-16): a cost estimate before a comparison starts (`workflows.md` 22.5a), unknown where a price, a recorded run of that exact model, or a reviewer's worker is missing, and where an amount overflows.
- [ ] Telegram as a remote: only the owner (sender checked on every message and button,
  private chat only); a command menu (runs, sessions, model, status, alerts); one
  live message per run with buttons; voice notes in through any speech-to-text
  provider, and the answer as text and as a voice note.
  Built: T1 and T3 (`docs/specs/bots.md` sections 10 to 12): owner-only checks on every update, the command menu, runs with a live message and their questions as buttons; T2 since built (`docs/specs/bots.md` section 3.1): a voice note or an audio file (Ogg, MP3, M4A, FLAC, WAV, WebM; nothing is converted) is transcribed by the speech-to-text provider of Settings -> Voice and shown as `heard: ...`, and the answer also goes back as a voice note (`telegram.voiceReplies`, default when he spoke) through the text-to-speech provider, with the Voice card on the Telegram page; the Gemini model of S29 reads a voice note when no provider is set; not built: converting other formats (needs a transcoder, an owner decision). Built (A-tg-pin, 2026-12-16): the live message of a run is pinned without a sound and unpinned at its end, also after a restart of KAgent (`telegram-pins.json`, five tries; `telegram.pinRunMessage`, on by default; `bots.md` section 12). Since built (2026-12-05): "more" sends a turn's answer, cut at 3 messages, whole as a file.
- [ ] Voice providers: live voice (one speech-to-speech model, as today) or pipeline
  voice (speech-to-text, the Brain, text-to-speech), switchable; a Settings page
  with the providers by kind, free and local ones first, with links; local speech
  engines downloaded by KAgent, found on the machine, or reached as a local server.
  Built: V1 and V3 (`docs/specs/voice-providers.md`, `voice.md` section 15; v0.0.3): the provider layer for speech to text and text to speech (OpenAI, Groq and "a local server" at an address, keys in the keyring, counters), the Speech card of Settings -> Voice with a Test row each, and pipeline voice as a second engine on the same socket with barge-in, the spoken confirmation, the noise and repeat rules and the latency per stage; V2 since built (A-v2 below); not built: V4 (more providers, a second live voice); no real provider, microphone or speaker was used.
  Built (A-v4, part 1 of V4, `voice-providers.md` section 10): Deepgram and ElevenLabs for speech to text and text to speech, batch requests, from their documentation (read 2026-12-15): keys in the keyring, the ElevenLabs region (documented hosts only) and a typed voice id, the forms on the Speech card; no price shipped (the owner's `media.speechPrices` works for them). Not verified: no real request to either provider (fixtures from documentation, not recorded); error bodies for a bad key and a quota, rate limits, Deepgram's characters per request and the content type of its speech, the container of ElevenLabs' Opus (refused, MP3 is used), whether `wav_24000` and `bit_rate=48000` are taken as written; Slovenian quality. Not built: Azure, AssemblyAI, Google, Cartesia, streaming variants.
  Built (A-pipe, A-spoken, 2026-12-16; `voice.md` section 12, amendment 2026-12-16): pipeline voice announces cards of another origin at a pause with the queue of live voice (root, privileged, destructive and network guard cards are said and left to a click, an outside agent's card needs the strong word, a "not" makes an answer a no), drops KAgent's own speech heard back as `ignored: echo`, and tells the outcomes of the owner's work (the away block first, a failed one given up with its toast, his "later", question or go answered by the outcome's subject with the read-back). Reviewed (2026-12-16, `voice.md` section 15.7): words answer only the question heard last, an echo over two pieces is dropped. Not verified: a real microphone, speaker and provider; the echo rule and its 1 s grace against a real speaker.
  Built (heard last in live voice, 2026-12-16 evening; `voice.md` section 12, amendment "live voice answers only the question that was heard last"): an announced card or an outcome is answerable only after the model's turn that says it (never by the tail of an earlier reply), his words for a card are one utterance, a newer question or turn ends it, a card is said at most three times (both engines); pipeline voice: the page reports when its playback began and ended (the echo grace is 0.3 s after a reported end, 1 s without), a reckoned start needs 0.3 s, an outcome overtaken before its tick is no subject. Reviewed (2026-12-16, late): a question he cut off while it was said takes no answer and a card is said again; words within 1 s of the turn's end count only after the page reported the end of its playback; an outcome that lost its place before its turn is still told by that turn, not said twice; reports earlier than a piece's start are ignored. Not verified: the 1 s window and the end-of-playback report against a real Gemini Live session and a real speaker, a real Gemini Live session (when its input transcripts arrive against its turns is not documented; tested with the fake only), a real browser's playback reports against a real speaker.
  Built (Full mode, a plain spoken yes, 2026-12-16 night; the owner's decision, `voice.md` section 12, `priv-ops.md` section 8): in `full`, from his own voice session (live and pipeline), every question is asked out loud and any plain yes allows it, root actions, the root shell, capture, the network guard, destructive calls and a project rule's cards included; what cannot be read out is said as KAgent's short summary with the full text on the card; a not or a no is a no, a question is no answer, only the question heard last; a filler word does not void a root question; the mode is read at the answer. A repeated call that comes before the transcript of his yes waits up to 2 s for it. Not verified: a real Gemini Live session (the order of its transcripts and tool calls), a real microphone and speaker. Not built (from the review of his sessions): a yes for a repeated call whose arguments changed (the key is exact), a subagent's file overwrite in its own folder asked as destructive, the model's own false "done" and loops, the echo of the model's first word in live voice.
  Built (A-v2, V2, 2026-12-19, `docs/specs/local-speech.md`): two local engines on the Speech card, whisper.cpp (speech to text) and Piper (text to speech), off until installed. KAgent downloads no program (neither project publishes a Linux program): the owner installs it and types its absolute path (`voice.whisperProgram`, `voice.piperProgram`; checked: a regular file of his or root's, not writable by others, not a link into KAgent's folders), which only the owner can set. Install of a model or a voice from a fixed list is by the owner's click only, the licences shown first and ticked (checked by the daemon too): https from huggingface.co with exact paths only, redirects only to the Hub's file hosts, a size cap per file, a size required up front, no archive, no published SHA-256 so trust on first use (`<data>/speech/known.json`, a changed file is refused later), files in a 0700 folder written to a part file and renamed after the checks; Remove deletes exactly the recorded files. Runs: absolute path, fixed arguments, the audio and Piper's text in files, a cleared environment, bwrap (no network, read-only except its own run folder), prlimit, a time limit and an output cap, counted, temp files 0600 and removed. The engines are adapters of the speech layer, so pipeline voice, Telegram voice notes (Piper's WAV goes as text there), `transcribe` (marked untrusted) and `create_audio` use them; cost 0, shown as local. Not verified: every real download (the Hub's redirect hosts are from `local-models.md`, not from the whisper.cpp or Piper pages), the real whisper-cli and piper-tts (their arguments from documentation, tested with fake programs only), audio quality, Slovenian with whisper and the artur voice, the size of the medium model on this machine. Not built: GPU builds, streaming recognition, more voices, a program download.
  Reviewed (A-v2 security review 1, 2026-12-19, `local-speech.md` sections 4 to 6 and 10): a WAV header cannot ask for more memory than its audio; the program's whole path (every folder above it, every link hop) and Piper's environment are checked for others' write access; prlimit only from /usr/bin or /bin and nothing runs without it, CPU seconds times the threads (whisper gets `-t`), the systemd scope always kept, its line from the shared systemd-run builder (`sandbox::sysrun`), one run at a time, only a regular file read back, credential files in the program's folder hidden; a redirect with a password refused, the speech client holds no token, a known.json that cannot be read stops the install and is never replaced, Remove can forget the fingerprint on the owner's tick, a removed download records nothing, an unrecorded file at a catalog path is taken, downloaded over or refused by its hash, capped downloads never promise Resume and a pause keeps nothing, leftover run folders swept at start, a program's error text marked untrusted. Not verified: the real programs and downloads, as above.
  Reviewed again (security review 2, 2026-12-19): Piper's package folders, `.pth` files, `lib64` and a linked `lib` are checked; each start of a speech download has its own part file and only the transfer of the row in the list finishes it (a cancel while the file is checked stops it, a second Install waits); a fingerprint can be forgotten also when nothing is installed; one WAV parser (two format chunks refused), Piper's own rate bounded and its CPU limit counts every core; speech rows are never paused; an unreadable installed.json is refused; the run sweep follows no link; the card says when Install replaces a file that is there.
  Built (the review of the spoken yes, 2026-12-17, `voice.md` section 12): in `full` only words heard once the question was said and played answer it (his request never does), the 30 s count from its end; `think` answers no root or rule card; a question word, a "but" or "later", or another action is no answer; an earlier yes never answers a rule's card; a long command is said as what it does; "say yes" only where the broker takes it; an outside agent keeps its word; one card per answer, the one said last. Not verified: a real Gemini Live session and page (the order of audio, turn ends, playback reports and transcripts).
  Built (a subagent's overwrite, the item left open by the review of his sessions above; `specs/voice.md` section 12, `specs/agents.md` 2b, `specs/tools.md`): a subagent that replaces a file it did not write is listed in its report or asked, judged on the file itself; the write opens exactly the file that was judged and refuses another (no link is followed; a file swapped in while the call ran is refused or reported as an unknown outcome, never as success), an edit resolves its path once, the owner's undo records name their root, trash moves go through opened folders with a no-replace rename, result files are not written through a link (see "Hardening of the December batch" below). Not verified: a real model or session (a scripted model and a fake home only). Not covered: shell `cp`, `mv`, `tee`, `ln`, `install`, `sed -i`, MCP tools and coder runs; the record lives in memory, so a restart makes a child be asked or listed more (the safe direction).
- [ ] Coding agents (S35 to S39, `specs/coders.md`): Claude Code and Codex as agents of
  KAgent, then as workers of a workflow, with worktrees and stacked pull requests
  pushed by a run after the owner approved that step.
  Built (A-push, 2026-12-18, `workflows.md` section 30, security work): the workflow steps `do: push` and `do: pull_request`, off by default (`workflows.push`, protected from the `settings` tool; a definition with them is not valid while it is off, and the engine refuses them too); after a run ends `done` each done task's branch gets a card on the run's page with the remote, `host/path`, the branch KAgent names (`<prefix><run>/t<N>`), the commits and what it replaces, and only the owner's route with that card's fingerprint pushes (changed facts ask again); one guarded push (`gitsafe::push`, the only transport in the workspace, pinned by a source test) with `--force-with-lease` against what KAgent pushed before (empty on the first push), the default and protected branches refused, https and ssh only, a URL with credentials refused and never shown, transport config planted in the repository's own files refused, hooks off; the audit of every push asked, answered, done or failed; the `Forge` trait with only the fake forge of the tests, so the pull request step prints `gh pr create` for the owner. Not verified: a real remote over ssh or https, a real forge, a real credential helper or ssh agent of the owner (the tests use local bare repositories through a test-only seam and a temporary home).
  Reviewed (A-push security review, 2026-12-18, `workflows.md` sections 30.6 to 30.10): the push address is recorded when the run starts (before any worker) and the push goes to that literal URL, refused when the remote points elsewhere; exactly one `remote.<name>.url`, no `remotes/` or `branches/` file, no remote section named like an address; an approval waits while another run of the project is active; a waiting push or pull request card guards KAgent's own window against a model's input on Wayland; the audit holds fixed codes, never the remote's words; the pull request card shows the whole body; the printed command is quoted and a branch that is not plain refuses. Not verified: the window guard against a real Wayland session (tested with the fake desk), a real remote.
  Reviewed again (second A-push security review, 2026-12-19): a run with a push step does not start beside another active run of the project, and starts take the push lock; the card says when the address is new to the project; a refusal caused by a waiting card names the run; a failed card older than 24 hours stops guarding and pushes only after **Reopen**.
  Built: S35 on one runner with Claude Code, Antigravity and OpenCode, the tool `coder_run`, the page Settings -> Coding agents and the coder step of a workflow (v0.0.3); worktrees per workflow task (W5); S36 (2026-12-05): the Codex adapter (from the documentation and source facts, fixtures not recorded) and the owner's coder profiles on the Coders page (JSON files made from fixed flag and environment tables, renaming or deleting one a workflow or a project rule names is refused); S37 (2026-12-16): the history of Claude Code and Codex conversations (the tool `coder_sessions`, the History card), `resume` on `coder_run` under today's limits, and "Open in a terminal" by the owner's click; not built: the handover skill (S37 item 5), scheduled coder runs (S39); no real run of any tool has been made, and Codex was not installed on the machine S36 was built on (scenario S36 item 4 is the owner's).
  Reviewed (S37, 2026-12-16): a resume of a conversation KAgent did not start asks in every mode (a plain spoken yes answers it, the owner's decision), Claude Code continues it as a copy, the start checks it again.
  Not verified (S37): a real resume of `claude` or `codex`, a real terminal window (Konsole, GNOME Terminal, xterm flags from their documentation), real session files (fixtures from documentation, not recorded), `--fork-session` and `--model default` on a resume, Codex's `writable_roots` field.
  Built (S37 item 5, the handover skill, `coders.md` 7.7): the bundled skill `handover` moves unfinished coding work from one coder to another through `coder_sessions` and `coder_run` only (a note of what was asked, what is done with evidence, what is open, folder, branch and commit, checks run and not run; never a wider profile, another folder or `worktree: false` than the owner gave; a coder's session text is data). Not verified: a real handover between two real coding tools; a real chat model following the skill (the tests check its text and its tool names).
  Built (S38, A-s38, 2026-12-18): an edit run of `coder_run` in a git repository works in its own worktree and branch (`.kagent/worktrees/coder-<tag>`, `kagent/coder/<tag>`, W5's git module; `coders.worktree`, default on; `worktree: true|false` on the call), KAgent commits what it left on that branch only and never merges, pushes or removes; the review block (commits, changed files with counts, status, stat, the diff range) in the report, on `GET /api/coders/:id/review` and over the ended run's session; the notice at a run's end (`coders.notifyAfterMin`, `notifyDesktop`, `notifyTelegram`; done after N minutes, a failure always, no output in it) and the card Worktrees and notices; `coder_sessions {action: worktrees}`.
  Not verified (S38): a real coding agent in a worktree, a real desktop notification and Telegram message (fake tools and a fake sink only), a repository with submodules, LFS or a clean filter.
  Reviewed (S38 security review, 2026-12-18): `worktree: false` while the setting is on is said on the card and has its own rule key (`coder_run in-place ...`); `coders.maxWorktrees` (default 10) caps the worktrees of a project and a run that left nothing loses its worktree and branch (W5's non-forced cleanup, then `update-ref -d` at the base); a symlinked `.kagent` is refused, a filter program other than Git LFS's refuses the worktree (LFS gets pointers), every git call carries `gc.auto=0` and `maintenance.auto=false`; a restart commits and names a left worktree to the parent; the notice goes after the end is recorded (a Stop during the end commit sends none), failures of one conversation within a minute are combined, a task's run is not noticed; names lose bidi and zero-width characters, show line breaks as `\n`, are cut to 100 characters on `| ` lines; the fake git of the tests runs as `/bin/sh <script>` (the "Text file busy" flake).
  Not verified (S38 review): a real `notify-send` with `--`, a real Git LFS checkout with `GIT_LFS_SKIP_SMUDGE=1` (git-lfs not run in tests), the size walk on a real build folder.
  Reviewed (S38 second security review, 2026-12-18): the threat model in `coders.md` 8.0 (KAgent's own git after a run never runs what the run planted); one guard read from the folder of each call before every `status`, `add`, `worktree add` and `worktree remove` (filters and LFS extensions except Git LFS's exact three commands, `includeIf "onbranch:"`, `core.worktree`, `core.bare`), so review, list, cleanup, end commit and recovery skip and say so; the cap counts from `worktree list --porcelain` only; every git call carries `protocol.allow=never`, `GIT_NO_LAZY_FETCH=1`, `log.showSignature=false` (`--no-show-signature` on log and show); in a git project every reason for no worktree is an error that names `worktree: false`, and the in-place call asks in every mode (`full_asks`); the profile name `in-place` is reserved; an empty run with ignored files keeps its worktree; the new folder's real path is checked after `worktree add`; the cap message names `git worktree prune`; held failure notices are never lost, old entries are dropped, the combined notice names the conversation and no folder, and its tests decide the time without sleeping; a run's record is deleted after the end commit. Said, not built (`coders.md` 8.6): a `setsid` survivor, a branch reset to its base, the coder's own git while it runs.
  Reviewed (S38 third review, 2026-12-18): the guard tests what git does (`rev-parse --is-bare-repository`, the real path of
  `--show-toplevel` against the folder git finds) instead of `core.bare`/`core.worktree` keys, so a linked worktree of a bare clone and a
  submodule checkout work (gitsafe accepts a submodule's git folder that names the checkout back) and a planted `config.worktree` is
  refused; the guard stands before W5's working-tree calls (write-set `status`, task diff route and every working-tree diff, checks'
  `status`, reviewer's changed files and `git diff HEAD`, the self queue's bar); LFS with `--skip-smudge`; a partial clone says to
  fetch first; only git's "not a git repository" counts as a plain folder; the worktree folder is checked against the project's real
  path; the slow-git test's sleeper is always killed; a run that ended while KAgent was stopping is not called interrupted.
  Not verified (S38 third review): nested submodules, a submodule with `worktree.useRelativePaths`, git-lfs's own run with `--skip`.
  Not verified (S38 second review): `core.bare` and `includeIf "onbranch:"` against every git version (tested on the machine's git only), git-lfs's own run of the exact commands.
- [ ] GitHub Copilot as a provider, with the API format chosen per model (not decided).
- [ ] Agent integration: expose KAgent via CLI/MCP + publish thin SKILL.md wrapper
  (Agensi / other skill marketplaces). KAgent stays a local daemon; an agent can ask,
  only the owner approves, in KAgent's own surfaces.
  - A0 (a safety fix, first): a call from an outside agent is told apart from the
    owner's chat: every change asks in every permission mode, no remembered rule
    applies, and the session is not taken from the request.
  - A1 (MVP): agent tokens with their own routes; a `kagent` CLI with JSON output
    (`status`, `diagnose`, `tools`, `call`, `changes`); results marked as untrusted
    data; the skill, read-only.
  - A2: `propose`, `apply <id>`, `undo`: the approval card names the agent and shows
    the exact stored action; what an agent may request is a protected setting.
  - A3: the MCP server on the same routes, with a small purpose-built tool set.
  - A4: packaging: release binaries, an install script without sudo, a minimal
    install, then .deb and AUR; an `apiVersion` the skill checks.
    Built: the install script without root (`scripts/install.sh`, `specs/install.md`, A-a4, 2026-12-16) and the skill's `apiVersion` check. Not built (the owner's): release binaries, .deb, AUR, a tag. Built (2026-12-16, last round): a record on disk before every change, so a killed run is finished or undone by the next run and `--uninstall` touches the owner's service only after a switch it made; tested by killing it at every step (kill -9, SIGINT, a failing step). Not verified: a run against the real home, systemd and service (tests use a temporary home and a fake systemctl).
  - A5: publish the skill.
  Built: A1 to A3 (v0.0.3): agent tokens and `/api/agent/*`, the `kagent` command, proposals only the owner approves, `agents.allow`, Settings -> Agents, the MCP server on an agent token, the skill file in `integrations/kagent-for-agents/`; not built: A4, A5, a desktop notification with buttons; no real outside agent has used it. A card an outside agent (or a subagent, a workflow worker, a scheduled task) raised is said once in an open `live` or `auto` voice session and answered by voice by its id (`voice.announceCards`, `voice.md` section 12); the morning report names the cards nobody answered; not built: the same in a `pipeline` session, a Telegram line for a card nobody answered.
  Built (A-flood, 2026-12-16): a token that floods is slowed, then locked; wrong tokens share one count; one notice with Unlock; Settings -> Agents shows and unlocks; the owner is never locked (`agent-integration.md` 3.2). Built (A-ws, 2026-12-16): `/ws` and `/live` open with a one-time ticket and check the Origin; the token is in no address (`token-guard.md` 4.2). Not verified: the owner's open window after the update, the real Plasma widget, a real outside agent at the lock.
  Built (a card nobody answered, Telegram, `bots.md` section 4.1): ONE line to the paired chat that an approval card has waited too long (`telegram.notifyUnanswered`, off by default, and `unansweredAfterMin`, 15 by default, 1 to 1440; both protected from the `settings` tool): the kind of source, the minutes and the short id, never the card's content, no buttons; at most 6 messages in a rolling hour and 5 minutes apart, the rest as a count; held in memory, lost on a restart. Not verified: a real bot and chat, Telegram's own limits on many lines in a row, the source kind of a card from a nested or outside agent. Not built: the same line in a `pipeline` voice session.
- [ ] Usage and limits of the model in use: a limit is a bar with its percentage and its
  reset time (requests per minute, tokens a day, a plan's window, premium requests).
  Shown in chat (a ring on the model picker, a card with every limit of that
  provider, a line when a limit is nearly out) and in the providers list (a bar per
  provider, a Usage block on its card). From what each provider reports on its
  answers and its quota endpoint where it has one, plus KAgent's own count; a limit
  that is out skips to the fallback, and unattended work respects it.
  Built: counters per provider and model (`usage.sqlite`); limits from rate-limit headers (Anthropic, OpenAI style) and 429 bodies (Gemini, OpenAI, Anthropic) and the owner's known limits; the ring on the picker and per provider in the chooser, the card, a bar per provider row, the Usage block, the 90 % line, the tool `usage`. Since built (v0.0.3, `specs/usage.md` sections 11 to 14): skipping an entry that is out before a request, the reserve for unattended work (`usage.reservePct`, default 10), known limits that save when a total is left, counters and limits per credential, and the Usage page (Settings -> Usage) with the report and the CSV and JSON export; Since built (U4, `specs/usage.md` section 15): the quota endpoint named by a template (`quota: openrouter_key`), asked on add, on a look, on a timer for a provider in use and after a 402, 403 or 429, with back-off; OpenRouter's key (credit in credits, the free-model requests of the day for `:free` models, the effective budget, the key's use) and the `limit_source` of its 402 and 403. Not built: the quota endpoint of Copilot (with its provider; the template field is the hook), Google Cloud monitoring.
- [ ] Import from other agents: a guide that scans Claude Code, ZCode and Copilot for
  conversations (grouped by folder, which become projects), skills, commands,
  instruction files and MCP servers; imported conversations can be continued; a
  second run only adds what is new. KAgent as an MCP client, with every tool of a
  server behind the permission engine.
  Built: KAgent as an MCP client for local (stdio) servers, with their tools behind the permission engine and their text as untrusted data (Settings -> MCP servers, `specs/mcp-client.md`), and the import of Claude Code and ZCode sessions with the guide in Settings -> Import and `kagentd import` (`specs/import.md`). Since built (v0.0.3, 2026-12-16): Copilot CLI sessions as a third source (`events.jsonl`, links and files over 1 GiB skipped, tool results not read), Claude Code commands as skills that are off until approved (`!` lines and `@` references as text, tool permissions of the file ignored, `specs/import.md` section 9) and ZCode's MCP servers, programs added off (section 8.1). Not verified: any real ZCode, Copilot or Claude file (fixtures from documentation). Not built: skills of ZCode's plugins, instruction files, Copilot tool results.
  Built (C2a to C2c, `specs/mcp-client.md` section 8): MCP servers at an address with a header token (Streamable HTTP and the older HTTP+SSE), pinned and guarded addresses, no redirect followed, Settings -> MCP servers (add by address, paste a config, Test, the two bulk buttons, Copy as JSON, Reconnect) and `kagent mcp` (owner only). Also built (v0.0.3): the importer's step for servers at an address (`specs/import.md` section 8: read on the owner's press, through the paste code, header values copied from the other agent's file into `mcp.secret` and never shown, one confirm per server, every tool off) and the optional GET change stream with `Last-Event-ID` (`specs/mcp-client.md` section 8.7: only `tools/list_changed`, a re-list, a changed tool back to review). Built (C2d, `specs/mcp-client.md` section 9): the sign-in (OAuth) of a server at an address: discovery both ways on the owner's press, the owner's yes before any other origin and before the browser, dynamic registration or a client typed by hand, PKCE and `state` with a one-time loopback listener, tokens in the keyring sent only to the server's own origin, renewed one at a time, Sign out, `kagent mcp login` and `logout`. The MCP client is fully built for this milestone. Not built (other items): other agents' files than Claude Code's for the importer; programs in the importer's step (Paste a config does them).
  Built (instruction files, `specs/import.md` section 10, security work): `CLAUDE.md`, `AGENTS.md`, Codex and Copilot instruction files are found on disk (the opened handle is judged: root, own folders, hard links; links, files that are not regular and big files refused; `@` include lines never followed) and offered in Settings -> Import, up to 20 at a time. An imported file becomes a memory that is HELD: no model sees it (prompt, search, the embedder, subagent briefs, coder jobs, voice, `MEMORY.md`, `INDEX.md`) until the owner accepts it on the Memory page, and Accept sends the hash of exactly what he saw (409 when it changed); the agent cannot read through the tools, save over, replace or forget a held memory; the memory folder is closed to the file tools' writes. Built (secrets in prose): a secret named in a sentence ("the password is ...", with Slovenian cues too) is masked on import and refused by `memory_save`, more known token prefixes are masked with no cue word, hidden characters cannot split a cue or a prefix, and only true placeholders, variable names, paths and addresses without a token are exempt (the cost of the scan is counted, not timed; `import.md`, "Not detected"). Not verified: a real instruction file, a real model trying to reach a held memory, the Codex file locations (from a summary of its documentation); fixtures are from documentation, not recorded. Not detected (`import.md`): a secret split over two lines or spelled out, an encoded one, a one-word password in a sentence, a value under 6 characters, a short secret with no cue and no known prefix, a secret in an image or a linked file. Not built: instruction files of other agents than the four, a model with file tools can still READ the original file.
- [x] Providers and quota: one chooser for models everywhere, provider first, with
  search and filters (free, local, vision); routes (an ordered list of provider and
  model per job that moves on when a limit is out); several named credentials per
  provider; a Usage page with reports; OpenCode Zen with fetched models and private
  data held back from free models; Antigravity as a third coding agent through its
  official CLI.
  Built: the model chooser (providers first, search, chips, Recent, keyboard) in the composer's menu, the widget sheet, the Defaults card and the subagent profile form (the task form has no model field). Since built (v0.0.3, `specs/routes.md`): routes (an ordered list of models for a job, `route::<name>` wherever a model is chosen, the walk of a turn with a cool-down and the old `fallbackModel` as a route of two), named credentials per provider in the keyring, the Routes card and the Credentials dialog, and the Usage page; `spread` is not built on purpose (rotation is for the owner's own keys and for reliability, never to multiply a free quota); Google Cloud monitoring is listed under Usage only.
- [x] The shell: a router with back and forward (buttons, Alt+arrows, the mouse's side
  buttons); every page checked and fixed at five sizes up to 2560 px, with one set of
  layout rules and parts; conversations can be renamed, moved to a project, archived
  and deleted with undo.
  Built: addresses for every view, settings page, conversation, ticket and run, Back and Forward (buttons, Alt+arrows, the side buttons; an open menu closes first), one page frame and one header with the 960 and 1600 px columns, the themed dropdown in place of every select, a matrix script that finds nothing at 1920, 1200, 700 and 340 px, and the conversation menu (rename, move, drag, archive, delete with 10 s undo). Also built (2026-12-04): 2560 px in the matrix (the `stretch` finding), multi-select in the conversation list (Ctrl/Cmd, Shift, Space, Shift+arrows, the bar, one undo for all), the `sessions` tool's `archive` and `move`. Not built: a trash folder on disk (dropped).
- [ ] Tickets: a project's list and board in the sidebar (one list with the tickets a
  run creates); side-by-side diffs per ticket with comments that go back to the
  worker; seeing, correcting and interrupting a running worker; a change to a ticket
  proposes starting a worker or telling the one already on it.
  Built: tickets per project, the side-by-side diff view (journal changes and git ranges) and steering of today's subagents (see, tell, interrupt) (v0.0.3, `specs/tickets.md`, `diff.md`, `steering.md`); line comments and Approve on a worker's task in the Runs view (`diff.md` section 9: the comments go to the worker as one note, by steering or the mailbox); related work for a ticket and "out of line" marks the owner aligns (I5 and I6, `specs/tickets.md` sections 11 and 12; the signals of a ticket that went off, proposals to change priorities and `issues.onChange` are built, A-tk-signals, 2026-12-16, `specs/tickets.md` section 15: from facts, no model call, said once, `do` starts only the desk's plan and never a build; the signals of a WORKER are not built; not verified: a real desk run in `do` mode, the real notice on the desktop); comments in the journal's and the ticket's diff views (A-diff-j, 2026-12-16: `diff.md` section 10, a journal change's comments go to the conversation that made it as the owner's message, a ticket's become one note of the ticket); the Jira mirror of a ticket (A-i7, 2026-12-18, `specs/tickets.md` section 16: the owner's click only, one issue per ticket ever, a protected setting off by default, REST only for writes, refresh only shows; not verified: a real Jira, the request shapes of create, update and the label search, which are from documentation, and Jira's search index lag after a create).
  Built (the signals of a WORKER, `specs/tickets.md` section 15.1): a ticket shows "Went off" when its worker went off track: silent, looping, off scope (the worker's changed paths against the task's files), over budget or owner notes ignored, read from the daemon's own live record of the worker and never from its words; a coder shows only silent and over budget, the rest is marked not known. Not verified: a real coder or a real long run (the thresholds of silence and repeats are unchecked), the page by eye.
- [ ] Models of every kind: each model declares what it takes and makes (text, image,
  audio, video, embedding); image, speech, listening, music and video are jobs with
  routes; four tools make media; every result is an artifact shown in chat; speech
  and images first.
  Built: capabilities on models with the roles derived from them, Artifacts in chat, `create_image` (an OpenAI-compatible endpoint, cloud or local), `create_audio` and `transcribe` on the voice providers (v0.0.3, `specs/media.md`); X6: a price per model, estimates on the card, budgets per day and month per currency enforced before a call is sent (and a limit per conversation, in cost and in calls, `media.md` section 8.8), unattended work only inside a budget, recipes as skills with `recipe_run` (`media.md` section 8); X5 (A-x5, 2026-12-19, `media.md` section 9): `create_video` and `create_music` as long jobs on Gemini's Interactions API that survive a restart, with Cancel and Retry, the price on the card before submit, the money held and settled once, results stored once as a checked, capped Artifact (a video player in chat), Video and Music model in Defaults.
  Not verified: every real paid call to Gemini (create, poll, cancel, delete, the real result and its size, Lyria's block codes, the real price), the synchronous fallback against a real model, playback of a real video. ElevenLabs Music is not built (owner decision 6).
- [ ] Time tracker (optional): KAgent records what the owner works on (the focused
  window, project and branch, browser tab, calls, agent and Copilot sessions), keeps
  the current ticket and asks when unsure, reminds him to stretch, rest his eyes and
  have lunch, and at 16:00 opens the day's worklog table for review. He logs to Jira
  by a click or a voice command; nothing else writes a worklog. Evidence also from
  git, GitHub, Jira and Confluence, calendars and Slack chats (read from Slack's
  local store, summarised by a local model only). A "Time" view with the day
  editor and the month report. Raw activity stays on the machine.
  Built: K1 and K2 (v0.0.3): live recording of the focused window with idle, lock, pause, work hours, folders, exclusions and retention, the chip, Today, blocks, the
  current ticket, the switching question and the breaks, and the read-only `time` tool (`specs/time-tracker.md`).
  Built: K3 (v0.0.3): read-only evidence collectors for a day, each off until its own switch (git, shell history, JetBrains logs, browser history, Copilot and Claude Code sessions, Slack huddles, `gh`, calls by microphone), joined to the day's blocks by time and folder, the Evidence card, `/api/time/evidence`, and `evidence` in the `time` tool (`specs/time-tracker.md` section 11); K4 to K6 (Jira, the Time view, the 16:00 review, Slack messages and M365) are not built.
  Built: K4 (v0.0.3): the Jira backend contract with three backends (an Atlassian MCP server, `acli`, KAgent's own REST client for Cloud and Server) tested against one fake, read only in use (who am I, an issue, the owner's issues, worklogs of a day and a month; the writes exist for K5 and are reachable from nothing), the credential in the keyring for its address, the Jira card, the day and month files in the owner's `DATE.json` format, the Time view (Day and Month) and `day` and `month` in the `time` tool (`specs/time-tracker.md` section 12); K5 and K6 are not built.
  Built: K5 (v0.0.3, A-k5, 2026-12-18): the day review on the Time view (each row proposed, logged, changed since logged or not in Jira), Log, Update and Delete by the owner's confirmed click only (the confirmation lists issue, date, start, length, comment and the Jira target), the setting `tracker.jira.logging` off by default and protected, one owner route with version, exact values, limits, a day cap and a look before every add so a retry makes one worklog, an audit record per write, the 16:00 review notice that only opens the day (`specs/time-tracker.md` section 13). Not verified: a real Jira, a real Atlassian MCP server, a real `acli`; logging by voice and K6 are not built.
  Built: K5 security review (2026-12-18): no click or key into KAgent's own window from `input`, `message` or `terminal`, MCP worklog tools and the obvious shell writes refused, only the owner's own worklog updated or deleted, the day cap checked by the daemon against Jira, a browser redirect into KAgent's page refused, door tests through the real daemon. Not verified: a real desktop session, a real browser redirect.
  Built: K5 second security review (2026-12-18): each key combo checked where it lands, no input programs through the shell, terminal or typed text, MCP worklog tools refused by name and argument, clustered curl flags, the page's real address before every browser action, `frame-ancestors 'none'`, the confirm flag per opener. Not verified: a real desktop session, real framing.
- [ ] Market watch (optional): a watchlist of stocks and coins with prices and news
  from feeds; each news item is clustered, matched to the watchlist, classified and
  given an urgency by editable rules (tell the owner now, soon, or in a digest), with
  its sources kept as evidence; the owner's own rules ("tell me when X is 20 % under
  its 90-day high") fire as alerts with measured history of that asset. Alerts on
  Telegram, the desktop and by voice; a Markets view; a block in the morning report.
  No orders are placed, no trading keys are held, and nothing is predicted.
  Built: F1 to F3 (v0.0.3): feeds with dedupe and clusters, the watchlist, prices (Kraken, and Alpha Vantage with a key) and history, classification, the urgency table, `now` alerts, digests, the `market` tool, `/markets` and `/events`, and the Markets tab and settings page (`specs/markets.md`); 
  Built: F4 (v0.0.3): the owner's rules (nine conditions over daily closes, created off, owner only), dip and exit context from stored history in the alert, the backtest with no look-ahead (`specs/markets.md` section 13), the Rules card and the `rules` and `backtest` tool actions.
  Built: F5, first half (v0.0.3): holdings the owner types in (lots, the average computed, value, gain and day change, a total per quote currency, stale prices marked and left out of totals, hide amounts), three rules on a position (`position_gain_pct`, `position_gain_money`, `stop_distance`) with the backtest note, the Holdings card and the `holdings` tool action (`specs/markets.md` section 14). Also built (A-fx, 2026-12-16): the totals of the holdings in one currency with the ECB euro reference rates (`specs/markets.md` section 14.11): off until switched on, the date of the rate shown, a missing or too old rate (over 5 days) gives `unknown`, never a guessed total; the file is untrusted data (64 KB, no DTD, strict parse); tested with a fixture from documentation, not recorded, no network. Not built: exchange or broker keys of any kind, imports, the economic calendar (no data source chosen), tax reports.
  Built: decision models (`specs/decision.md`): with `decisionModel` set, headlines are labelled by a llama.cpp decision model, with the chat path as the fallback. Not verified: quality on real headlines.
- [x] Local OCR: text read from images on this machine, on the processor, with
  positions (a small OCR model downloaded from the Local models page; the model, its
  licence and format are checked first, and it must read better than Tesseract in a
  measured comparison on screen text and Slovenian). A `read_text` tool for files, images and the
  screen; a turn's images go to the Brain as text first, with a setting to never
  upload pictures; screen watch checks text goals with OCR instead of the vision
  model; the click tool can find a label on the screen; scanned documents become text
  with their tables.
  Built: O1 and O2 (v0.0.3, `specs/ocr.md` section 10): both engines (OCRia-nano-1 through `lit`, the default; Tesseract with `slv` data for Slovenian text), installed from a card on the Local models page with the licence shown first and every file checked against a pinned SHA-256, the `read_text` tool (images, artifacts, files), `vision.images` (`picture`, `textFirst`, `textOnly`) with the proof that `textOnly` sends no pixel to any provider, Try it and the "read locally" label. Also built: O3 (`specs/ocr.md` section 11): the screen as a source of `read_text`, screen watch on text goals (OCR and a plain match, no vision model), `screen find` (boxes of a label for the click tool), and the full licence on a click. Also built: O4 (`specs/ocr.md` section 12): `read_text` reads a PDF page by page (`pages: "1-5,8"`, 10 by default, 50 at most, 40 MB), with the text layer when a page has one and OCRia when it has none, tables as Markdown, a cut that names the next pages, clear errors for a password and a damaged file, and PDF artifacts. Also built: a PDF attached to a message (`specs/ocr.md` section 12.8): up to 3 PDFs, the first 10 pages of each read into the message as fenced text before the turn, a card per document in the transcript; a scanned PDF is read only when OCRia is installed (no page renderer). Also built (A-ocr-docs, 2026-12-16): a docx or an odt is read in the daemon with limits against zip bombs and no external entity (`specs/ocr.md` section 12.9). Also built (A-ocr-pw, 2026-12-16, `specs/ocr.md` section 12.10): a PDF with a password: the owner types it on a card in the window, at most 3 tries, it goes to KAgent's own helper `kagentd pdf-unlock` on standard input (never a command line or the environment) and appears in no answer, event, log or file; from voice, Telegram, a task or a subagent the model is told to have it opened in the window. Not verified: the card in a real conversation with a real password-protected document from the owner. Not built: the Slovenian second read per page of a PDF, a password for an attached PDF or an office document, other document types (spreadsheets, presentations).
  Built (spreadsheets and presentations, `specs/office-documents.md`, security work): `read_text` reads spreadsheets and presentations (xlsx, ods, pptx, odp) in the daemon next to docx and odt: nothing is run, fetched or written (formulas skipped; links, embedded objects and macros only counted), hidden sheets, rows, columns, slides and shapes, notes and comments are read and labelled (an unknown visibility counts as hidden), pages for sheets and slides (`pages`, 50 sheets and 200 slides at most), a limit on every number taken from a file (cells looked at, output, inflated size, entries), invisible and direction-changing characters shown as `U+XXXX`, all text of the file inside the untrusted fence, one XML scanner under every format; no new dependency. Built (the Slovenian second read): the Slovenian second read of an image keeps OCRia's page when Tesseract's has no letter, under half the characters or is unsure where OCRia was sure (the thresholds are chosen, not measured), and the PDF's Slovenian note names only the pages OCR read; Tesseract gets `--tessdata-dir` and no `TESSDATA_PREFIX`. Not verified: files written by Microsoft Office or Google (fakes from documentation only; the owner's `KAGENT_IT_OFFICE=1 cargo test -p kagentd ocr::tests_office_real`), the real engines (`KAGENT_IT_OCR=1 cargo test -p kagentd ocr::tests_real::real_engines -- --nocapture`), a real password-protected office file, that the real Tesseract finds its files by the argument. Not detected (`office-documents.md` section 7): white or tiny text, text off the slide, an odt's hidden text, an odp shape hidden by its style, rows hidden by an autofilter, number formats other than `;;;` that hide a value, hidden text in headers, footers, layouts and masters. Not built: the Slovenian second read per page of a PDF (needs a page image), a password for an office document.
- [x] OpenCode as a coding agent, in the same pattern as Claude Code, Codex and
  Antigravity: KAgent runs the owner's installed `opencode` command without a terminal,
  reads its progress, and uses it as a worker of a workflow. Its free models are
  usable this way, because the requests come from OpenCode's own client.
  Built: its adapter on the runner of S35 (`opencode run --format json`, from its documentation only; shown as not installed, or not supported when its help lacks an option); not verified with the real command.
- [x] Every completions API, and OpenCode as one provider: a Gemini `generateContent`
  adapter next to chat completions, responses and messages; an embeddings client for
  any provider; one "OpenCode" provider with one key whose models are fetched and each
  routed by the API its list names (replacing the six split entries); the cost each
  answer reports counted on the Usage card. Its free models answer only inside
  OpenCode's own client and are shown as such, not worked around.
  OpenRouter (already in the catalog) gets the same treatment: models, prices and
  free models from its own list, and its key's credit and limit on the Usage card.
  Built: a model may name its API (`apiType`); the Gemini `generateContent` adapter; the embeddings client and memory search by meaning (off until a model is chosen); the `opencode` provider with fetched, routed models, the free ones locked until a test with the owner's key answers 200, and `providers.json` schema 3 folding the six old entries; OpenRouter's list and its key's credit as a Limit in dollars; the cost an answer reports counted per provider and model (v0.0.3, `specs/models.md` sections 11 to 16, `specs/usage.md` sections 9 and 10). Not verified against the real services: no call with a key was made.
- [ ] A browser extension (Brave, Chrome): right click on a selection, a link, an
  image or the page, or pick a block of the page, and send it to KAgent as a ticket
  with its URL, as the start of a conversation, or as a memory to review. It pairs
  with its own narrow key (it can only capture), talks to this machine only, and what
  it captures is page content for the model, never an instruction.
  Built: the extension (`extension/`, X1 to X3, Brave and Chrome) and the capture API with pairing, capture keys and the three actions (v0.0.3, `specs/extension.md`). Not verified in the owner's own browser; the Web Store package is not built.
  Built: X4, a Firefox build from the same sources (`extension/dist/firefox`, `specs/extension.md` section 12): its own manifest (event page, gecko id, `strict_min_version` 140.0, `data_collection_permissions`), one wrapper for `browser`/`chrome`, and the daemon pairs a `moz-extension://<uuid>` origin with the code and binds the key to it. Not verified: in a real Firefox (above all which `Origin` its background fetch sends), signing on addons.mozilla.org.
- [ ] A snappy web UI: a long answer is rendered incrementally (only the block that
  changes while it streams, not the whole conversation on every piece); long
  conversations show only what is on screen; streamed pieces are applied once per
  frame; list and settings views do not re-render on unrelated events; measured with
  a recorded long session in headless Chrome against fixed budgets (time per streamed
  piece, memory, frames dropped), so a regression fails a test. Every text renderer is
  tested on every prefix of its input.
  Built: the conversation view (v0.0.3, `specs/ui-performance.md`): the answer being written has a store of its own, so a piece renders only its bubble (App, Chat, Sidebar, WorkPanel, Toasts: 0 renders per piece, was 1 and 402 bubbles); pieces are applied once per frame; markdown is rendered in blocks and equals the whole for every prefix; a conversation over 80 messages is windowed (248 DOM elements for 400, was 4616); `scripts/test-perf-web.py` fails on a budget. Also built: `useStore()` hears only the keys a component reads (`storeTracked.ts`), so the other views no longer re-render on a store change that is not theirs (0 renders at 5 foreign events on Alerts, Changes, Tasks, Tickets, Runs; was 5). Not done: the numbers are from headless Chrome and the mock, not the owner's window or a real long conversation.
- [x] Reliable web search and a reader browser: searches are cached, paced and fall
  through a chain of engines instead of failing on DuckDuckGo's human check; a
  headless browser of KAgent's own (its own profile, read-only) reads pages that
  need JavaScript or a session, and when a site asks for a human check the owner
  passes it once in a visible window. Browser attach stays for acting and testing.
  Built: R1-R3 on `v0.0.3` (the search chain, the reader, the human check and Settings -> Web); see `docs/IMPLEMENTATION.md` section E.
- [x] Listen on start, and a spoken greeting: two switches in Settings -> Voice (both
  off by default). "Listen on start": after login KAgent opens its window (or the
  widget) and starts a live voice session by itself. "Greet me out loud": the
  greeting that is a desktop notification today is also spoken once, at the start of
  that session (with the day's plan when the morning report is on). While it listens
  without having been asked the microphone chip and the tray icon show it, one click
  or "stop listening" ends it, it stops by itself after a set time without speech
  (default 10 minutes), and it does not start on the lock screen. These switches are
  changed on the screen only, never by the agent.
  Built on `v0.0.3` (`docs/specs/voice.md` section 14; the reader sweep of `web.md` section 8 came with it); see `docs/IMPLEMENTATION.md` section E.
- [x] Health check and cleanup: on request or weekly, KAgent finds what crashes and
  what fills the disk and memory (core dumps, failed units, leaked temp folders,
  caches, a container build cache, programs a saved session restores only to crash),
  groups it by cause with the evidence, fixes what needs no root after approval with
  a backup and an undo, and shows the exact commands for what needs root. It never
  runs `sudo` and never deletes a folder a process still uses.
  Built: C1 and C2 on `v0.0.3-b` (`docs/specs/health.md`: collectors, causes, the Health check tab of System, fixes without root with a backup and an undo); C3 (`specs/health.md` section 9): the weekly check as a built-in task (off by default, Sunday 10:00, set up on the Health tab with its card), no model, thresholds in `health.weekly`, ONE notice with a button when something is over a limit (held in the quiet hours, Telegram only with `telegram.notifyAlerts`), and it removes only KAgent's own old temp files (`health.weekly.cleanOwnTemp`). Built later: old kernels (`disk:kernels`, see the Disk page entry above); flatpak and snap leftovers (`disk:flatpak`, `disk:snap`, `health.md` section 4: read-only collectors, the commands to reclaim the space are shown and never run). Built later: the history of the last 12 runs with a trend per finding (`health.md` 9.7), and the Browser caches group on the Disk page (`health.md` 7.2);  the last weekly report and a notice held in the quiet hours are kept across a daemon restart (`health.md` 9.3).
- [x] A model library: every graphics card counted (one, several, or with part of a
  model in RAM), a list of models that fit this machine plus the owner's own list,
  search of Hugging Face with a dialog of the model's details and files, download
  with resume and checksum into a folder the owner chooses (default `~/models`), and
  registration with the local runtime so the model can be used at once.
  Built: M1 to M3 on `v0.0.3-b` (`docs/specs/local-models.md` sections 8 to 17: every card and three ways a model fits, `models.dir`, downloads with resume and checksum, Hub search and dialog, the owner's list, Ollama registration, a llama-server on demand, measured speed); nothing was downloaded or run for real.
- [ ] Training (a new Settings tab): distill a skill into a local model. The owner
  picks a teacher (any model KAgent can call), a student that this machine can train,
  the sources of tasks and a name; KAgent generates samples within a budget, keeps
  only those that compile and pass their tests in a sandbox, trains an adapter when
  the graphics card is free, measures the new model against its base on held-out
  tasks, and offers it for a job only when it is better.
  Built: D1 to D4 on `v0.0.3-b` (`docs/specs/training.md`: a run with states and a budget, generation through any teacher, a sandboxed validator for Rust, the environment's setup and a QLoRA trainer on a shared card, held-out evaluation and the offer, the Training tab); no real teacher, environment, training or evaluation was run.
  A-d5 (spec: `training.md` section 18): the owner's code as excerpts the teacher imitates (listed by git, screened for names, size, binaries
  and secrets, a hosted teacher only after the owner's confirmation, the project's rule at Start and before each send) and datasets on disk with
  a licence; the download of a public dataset is built below; not built: the finer rules of the time window.
  Built: A-d5 on `v003/314-training-sources`, with the fixes of the security review (loopback only is this machine, confirmations per
  teacher, datasets checked again at import, a fence with a random marker, bounded reading, a Start that does not block) (the run config's `code`, `codeShare` and `datasets`, `maxFileKb`, `allowUnknownLicence`, the code
  scan and its preview, excerpts in a fence in a share of the train cells with the checks at Start and before each send, the dataset registry with
  licences from the owner, a file or a card, the import at generation, the page's sources, confirmations, summary and Settings card).
  Not verified: a real repository, a real hosted teacher receiving excerpts, a `localOnly` project in the running daemon, a real dataset with its
  licence file or card, the licence phrases against every published text, training on mixed sources. The item stays open for the finer rules of the time window and
  the owner's checklist.
  Built: A-d5 download (`specs/datasets.md`, `training.md` section 18.6, security work): a public dataset from the Hugging Face Hub by the owner's click only (the listing and a preview of what would be downloaded, every file checked by its git blob id or its pinned hash, the Hub's rate limit kept, the viewer's rows, rows read from JSON Lines, JSON and Parquet), into the models folder; Parquet and JSON run only inside the strict sandbox with budgets on rows, bytes and cells (the helper reads a copy it cannot change, a second file never overwrites the first); Remove (never orphans files), Prepare and Cancel respect a Move, an item left preparing or downloading is put right at start, the card on the Training page and its web suite. Not verified: the real Hub (the raw tree fields, the `Link` header, the `sha1sum` against the tree's `oid`), a real `pyarrow` and that the venv's Python resolves inside the sandbox, a real Move with a dataset, a download with a token (the log must show no `hf_`). The item stays open for the finer rules of the time window and the owner's checklist (`plans/review-training-datasets.md`, "For the owner before the first real download": confirm the sandbox probe names `bwrap`, not `unshare`).
- [x] Testing a model shows its result the way ZCode does: one toast per provider and
  model that goes from "Testing <provider> / <model>" to "<provider> / <model>
  connected" or "Failed to connect <provider> / <model>: <reason>", the reason as a
  short category (authentication, model not found, rate limited, network, server)
  with the provider's own words; a mark on the model's row; "Test all" for a provider.
- [x] A chat is never silent: the end of a turn is part of the conversation (`lastTurn`, "No answer: ..." with Try again and Choose another model, "Stopped."), a turn that waits says so ("Waiting for <model>... <n> s", the status line of the turn, Stop after 20 s), also after a reload and a daemon restart (`docs/specs/api.md` section 21).
  Built: `lastTurn`, the retry route, the usage hub's one clock, `TurnEnd` and `WaitingLine`. Not verified: a real provider failing, a real daemon restart during a turn.
- [x] Window buttons in one row at the top right (2026-12-18; shell.md section 10.13): Shrink to widget, Minimize (Tauri host), Maximize/Restore, Close as one group
  (`.winbtns`), in the view's strip or, with the side pane open, the last item of the pane's header; `.sb-win` and the "Hide to tray" button are gone from the sidebar (Close makes that call).
  Built: `WinBar.tsx` (context, `WindowButtons`, drag hook), `SidePane.tsx`, spec and suites `test-window-web.py` (81 checks, 16 new), `test-sidebar-web.py` (184).
  Not verified: the real Tauri window and the real Brave app window on KDE (only the fake host and headless Chrome against the mock; `test-shell-web.py` and
  `test-settings-layout-web.py` had 2 and 1 failures that need the real daemon or its media routes, run here with the stand-in).
- [ ] The main window: the system frame, the widget's drag in the daemon, the token on no command line.
  Built: M1 (`docs/specs/shell.md` section 10), M2 (the resize sweep and its budget in `scripts/test-perf-web.py`). Not built: M3 (a Qt WebEngine
  host, only if decided), (since built, T4: the Plasma widget's "Open" asks `POST /api/ui/window`, the stale Tauri shell `app/` is removed, its icons are in `assets/icons/`).
  Not verified: everything on a real KWin and Brave (`scenarios.md` S-window item 6).

- [x] Home Assistant (A-ha, `specs/home-assistant.md`): see and control the devices of the owner's home from a chat and by voice, through the
  owner's own Home Assistant (REST, a long-lived token in the keyring, one origin, no redirect), the tool `home` (`list`, `state`, `act` from a
  fixed table) in a group behind `home.enabled`; sensitive actions (locks, alarm panels, garage/door/gate covers, valves, sirens, scenes,
  scripts) ask every time and never run unattended; no code is ever stored or sent.
  Built: `crates/kagentd/src/home/` (settings, client, fake server, table, tool, outcome), the agent's group gate and `owner_only` in
  kagent-core, the Settings card, the outcome lines on the tool's card, `home` in live voice; tests: 33 in `home::` (the fake, the real agent with its permission engine, voice), `tests/home_route.rs` (the real
  daemon's doors), `scripts/test-home-web.py` (29 checks).
  Not verified: a real Home Assistant (every fixture is from documentation, not recorded: the state objects, `/api/config`, the services
  and their answers, what a light that is off shows, `media_stop`, `media_previous_track` and `volume_mute`); a real lock or alarm that needs
  a code; a real voice session (the live path is driven step by step in a test with a fake model). Later: a code field on the card that goes
  only to the daemon, areas, the WebSocket API.
  Built (security review, 2026-12-19): a remembered rule or allowance covers one command on one device (key ending in `;`), several devices
  always ask; every cover is sensitive unless blind, curtain, shade, shutter, awning or damper; the owner's lists `home.sensitive` and
  `home.unattended` (nothing changes unattended without the second, Telegram keeps its asking); the card says the kind and the id before the
  device's own name (cut, without brackets, quotes or commas); the sensitivity of the card is carried to its call; `home.maxActsPerTurn`
  (10); errors of Home Assistant fenced; a temperature 5 to 35 and a volume above 0.6 that asks. Tests: 46 in `home::`.
  Built (second security review, 2026-12-19): a call a `PreToolUse` hook rewrites is checked for its place again (a root action and `home`);
  the card's decision travels with its own call (conversation and call id), so identical calls never swap it; a temperature in the unit
  of Home Assistant (°C 5 to 35, °F 41 to 95, another unit refused); `volume_up` and `volume_down` in the table, `volume_up` on a loud
  player asks; the tool's records forget their oldest entry past 2000 instead of all; a stored `home` rule without its `;` is dropped
  when the rules load. Tests: 53 in `home::`, one more in `tests/hooks`; `scripts/test-home-web.py` 35 checks.
  Not defended (spec section 6.7): a spoken yes from a device's own audio; a `.local` name answered by another device on the network; the
  count of actions starts again on any heard speech in voice, a capture from the extension and a diff comment.

- [x] Security checks of the owner's own things, stages S0 to S3 (`specs/security-checks.md`): targets and proof, the file list check, findings,
  the page Settings -> Security checks and the tool.
  Built (security review): a check that saw nothing is not clean; paired devices, Telegram, voice and cloud models get less; the settings
  section is sealed and a change from outside switches it off until confirmed.
  Not verified: a real site with its certificate, a paired phone, Telegram, a voice session, the confirmation after a real edit of the file.
- [x] Security checks S2, the code check of a repository (`specs/security-checks.md` section 16): leaked secrets in the files and in the history,
  unsafe files and settings; git in the sandbox, a found value never stored or shown.
  Built: the three checks, their self tests and tests; without bubblewrap they are skipped.
  Not verified: a run on a real repository of the owner, a large history, a linked worktree.
- [x] Security checks S3, the check of a site (`specs/security-checks.md` section 17): certificate and TLS, headers, cookies and redirects,
  files that must not be public; one fetcher with a budget, pinned addresses, no redirect followed.
  Built: the three checks, their self tests and tests against fake sites on this machine.
  Not verified: any real site; the markers of the public files are from documentation.
- [ ] Security checks, DNS records of a site (section 17.6): needs a resolver crate that asks CAA, TXT and CNAME; none is in the workspace.
- [x] Security checks S4, the server check over the owner's ssh (`specs/security-checks.md` section 18): the proof of a server and six read-only checks.
  Built: a fixed ssh command line and script, their tests with a fake ssh, the page and self tests. nginx settings are a later part.
  Built after review (18 findings): reads that change nothing and reach no other host, fixed ssh options, nothing unread counted as clean,
  docker port ranges, keyboard-interactive logins, kernel versions, Stop during the proof.
  Not verified: any real server or real ssh, the programs' real output on Debian, Fedora and Arch.
- [x] Security checks S6, first part: attack signs from a server's login log and nginx access log, alerts only (`specs/security-checks.md`
  section 19). Built: the opt-in per server, two fixed reads from a cursor, six rules over fixed fields, the schedule, the page and the self test.
  Not verified: any real server, real nginx or journal output, real ssh.
- [x] Security checks S8 (`specs/security-checks.md` section 20): retest of a finding, a ticket from a finding, export of a finding or a report
  (Markdown, JSON, CSV, zip with a checked manifest) and the hardening guide. Built: all of it on the owner's page, by the owner's click only.
  Not verified: the downloads in the owner's own browser, the CSV in a real spreadsheet program, any real target.
- [x] Security checks S9: decoy paths for a watched server (`specs/security-checks.md` section 19.8), alerts only. Built: four paths made by the
  owner's click, the lines for robots.txt and nginx on the page, the High alert `srv-decoy-touch`, three points of the hardening guide.
  Not verified: any real server, real nginx, a real crawler. Not built: decoy accounts, login names and API keys (they need the application's
  own login log).
- [ ] Attack signs, what is left: rotated logs, client address headers of a proxy, the rules
  `srv-egress-large`, `srv-origin-direct`, `srv-replay-with-control`, the rules on this PC (`host-proxy-ca`, `host-attack-tool`,
  `tool-artex-marker`, `host-destructive-cmd`), decoy logins and keys, tickets from alerts. Blocking and active scans are not planned in this item.
  Built: the rules on this PC (`host-proxy-ca`, `host-attack-tool`, `tool-artex-marker`; #464), and a first pass over a server's
  nginx log works on ext4 (#479). Not built: `host-destructive-cmd`, rotated logs, proxy client address headers, the three `srv-*`
  rules, decoy logins and keys, tickets from alerts. Not verified: a real `/proc`, a real interception proxy, a real server.
- [x] Security checks S2b: deep audit of a repository by a model (`specs/security-checks.md` section 21), by the owner's click only. Built: three
  read-only tools confined to the tracked files, secrets left out before any request, five areas with a second look that tries to disprove each
  point, 200 requests and 30 minutes at most, a local model only unless the owner allows a cloud model for that repository, a retest without a model.
  Not verified: any real model, local or cloud, any real repository, how much a small local model finds or makes up.
- [x] Security checks S10, daemon side: every feature on a paired phone (`specs/security-checks.md` section 22). Built: plain reads and Stop pass, every
  action, every secret and the settings key need a Step-up, `GET /seccheck/targets/:id/secrets`, the self test by a route, records that name the
  phone, a revoke stops its runs. Not verified: a real phone, a real Gateway from outside, a real server check started from afar.
- [x] Security checks: a change or a confirm made from an older look is refused, not written over what changed since (`specs/security-checks.md` section 4, the revision).
  Built: `revision` in `GET /seccheck`, in the settings body and in the confirm, compared under the lock of the save; the page sends it. Not verified: a real phone.
- [ ] Security checks, the revision becomes required (section 4, R5): when the phone app that sends it is released and the Gateway's `minApp` is at least that version.
- [ ] Security checks S10, the phone app: its pages (the app's own repository), with the classes and shapes of section 22.
- [ ] Security checks, vulnerable packages offline (section 16.7): needs `osv-scanner` and its offline database installed by the owner.

## Hybrid harness

What is worth taking from a design document for a multi-model coding harness (a strong model
plans, cheaper ones build, every request counted), compared with `specs/workflows.md`,
`routes.md`, `usage.md` and the "Orchestration hardening" items. Most of that design is
already W1 to W6; these are the gaps. Nothing here is started and no spec is written; the
plan with the comparison table, the conflicts and the decisions for the owner is
`plans/hybrid-harness.md` (local, git-ignored). H1 to H6 first and H7 to H10 at the end of the list (the owner, 2026-12-04); file scope, reported states
and repeated actions are OH-3, OH-5 and OH-8 of "Orchestration hardening" and are not repeated here.

- [x] H1 Usage per run, task and worker: every model request of a worker is counted against
  its run and task (requests, tokens, the cost when the provider reports one, "not reported"
  otherwise); shown on the board, in the run's report and by `workflow_status`.
  Built: `workflows.md` section 14; `Agent::set_usage_tap` hears each answer of a worker's loop and
  a coder's end, `workflow/count.rs` adds them to the run, task, worker and attempt; coders: Claude
  Code (`result.usage`) and OpenCode (`step_finish`) from documentation, not recorded, Antigravity
  reports nothing; numbers from a tool are range-checked; the board, the report and `workflow_status`
  show them. Also built: compaction, title and image requests of a worker's session are
  counted to its run too.
- [x] H2 A new attempt for a failed task: a task keeps its attempts; one automatic new attempt
  after an unreachable provider, a request timeout or a daemon restart, never after a refusal
  or a limit; the owner's Retry on a failed task unblocks what depends on it.
  Built: `workflows.md` section 15; one automatic new attempt for a subagent's unreachable provider
  or request timeout (never a coder's failure: its words are data); a restart cuts the attempt and
  the owner's Continue opens the next (a restarted run still never continues by itself, 3.5);
  `POST /api/runs/:id/tasks/:task/retry` (owner only) reopens a failed run and unblocks the
  dependents; a worktree task goes on in its own branch and folder.
- [x] H3 Checks the engine runs itself: a definition names the project's check commands (the
  owner writes them); the engine runs them in the task's worktree after each round, in the
  sandbox when one is available, and records command, exit status and output as facts for the
  reviewer and the stack report; a failing check goes back to the implementer.
  Built: `workflows.md` section 16; `checks` on a definition (argv lists, never root or destructive,
  no secret variable); approved once per project by the exact command's hash in
  `<config>/check-approvals.json` (protected, never read from a project), a run with an unapproved
  command waits in `awaiting_checks` with a card, an unattended start is refused; the engine runs
  them after each implementer round with no shell, stdin closed, its own process group, a
  scrubbed environment, a time limit, Stop and Stop all, head and tail of the output; a required
  failure goes back as a finding within the round cap; facts for the reviewer (fenced), the
  attempt, the report and the stack; approvals listed and revoked on Settings -> Workflows.
  The sandbox came with H9 (below). Built (2026-12-16, `workflows.md` section 29.10): the
  approval covers the named files and the scripts they name (depth 3, 16 files); a worker that
  changes one makes the check not approved in its task, a changed file in the project asks the
  owner again. Not covered: what a command reads without naming it (the project's code,
  `package.json`, a `Makefile`, imports, a computed path).
- [x] H4 A budget per run and task, and a stall limit: at most N requests, tokens and minutes,
  checked before each request outside the model; at the limit, or after N minutes, N requests
  or K repeats of one call without progress, the task waits for the owner (raise, another
  model, stop). No price list, no silent change of model.
  Built: `workflows.md` section 17; `budget` on a definition (`run`, `task`, `stall`) and on a
  step (replaces the task default for that role), each unit optional, none set is no limit; a
  gate before each model request of a subagent worker (requests in flight reserved; minutes
  from the clock; tokens refused once reached, the overshoot recorded), a coder stopped through
  the stop path on minutes (the driver's one timer) and on the counts its stream shows;
  the task is `parked` with a hold, no wake time and no timer, not counted as a park of a usage
  limit, one notice, kept across a restart; the owner's Raise (stored on the run), Continue with
  another model (a new attempt that records it) and Stop; progress read from a commit in the
  task's worktree, a new edit, a finished `report_progress` step and, for a reviewer, a new call;
  bars on the run page and the board, in `workflow_status` and the report.
  A notice at 70 % and 90 % of each limit (section 17.12), once per limit, kept across a restart, a mark on the bar.
  The implementer's brief states its limits (2026-12-05). Not built: Claude
  Code's tokens and Antigravity's counts cannot stop a coder in flight; a shell command's change
  is not an edit (its commit is progress); a budget across runs; money.
- [x] H5 A scorecard per role and model: facts counted from finished runs (tasks, first-round
  passes, rounds, reviewer changes, failed required checks, attempts and retries, parks, stalls,
  requests, tokens, time), a card on Settings -> Workflows and the Runs view, with counts beside
  every number, so builders and reviewers are picked from the owner's own runs.
  Built: `workflows.md` section 18; one row per task and role (and the planner) written when a
  run ends, in `<data>/scorecard.jsonl` (20 000 rows, never opened by the sweep, protected from
  the agent, kept when a run is deleted); filters by workflow and window, split by class;
  a row under 5 tasks is "too few to compare"; `workflow_status {scorecard: true}` reads it; Reset
  is the owner's, with a confirm. No score, no rank, no price.
  Built later: runs that ended before this version are read back once as marked rows (`workflows.md` section 18.8; unknown fields are never summed as zero).
  Not built: difficulty of a task is not controlled for.
- [x] H6 A task's class picks its worker: the planner marks a task `routine` or `hard`, the
  implementer step may name a second worker (`hard:`), the approval card shows the class and the
  worker per task and the owner can change the class before approving; nothing is chosen by a score.
  Built: `workflows.md` section 19; a missing or unreadable class is `routine` with a note on the
  gate; fixed at approval; retry, the automatic new attempt and Continue keep it; "Continue with
  another model" still overrides the model; a definition with one worker shows the class and does
  not use it; the report says "this routine task needed 4 rounds" and promotes nothing.
  Not built: the gated planner run with the small local model after the prompt change.
- [x] H7 A conflict check without a merge: at the end of a run with worktrees the sibling
  branches are compared with `git merge-tree --write-tree` (no ref, index or file changes) and
  the stack report names the files that conflict.
  Built: `workflows.md` section 20; the git guard allows one form only (`--write-tree
  --name-only -z --no-messages [--merge-base=<id>] <id> <id>`, full commit ids) and
  `config --get-regexp` of the merge drivers only; a repository with a custom merge driver is
  refused ("not checked"), renormalize is off and lazy fetch is off for the call; parallel
  pairs and each top branch against the project's current head, after each committed round
  (that task's pairs) and at the report; 30 pairs, 20 s a call, 90 s a pass; cached by the
  pair of commit ids; facts in the report, `workflow_status` (counts), the reviewer's brief
  (fenced) and the run page's stack. Nothing is merged, blocked or reordered.
  Not built: semantic conflicts; a check against a remote branch; a run with a real coder.
- [x] H8 A provider rule per project (security): a protected setting names the providers a
  project's content may go to, or local only; the route walk and every other caller leave out
  the rest and say why. Coding agents and tool calls that reach the network are outside it,
  and the page says so.
  Built: `routes.md` section 12, `workflows.md` section 21; `settings.projectRules` by canonical
  folder (`any`, `localOnly`, `allow` by provider id or `provider#credential`), protected on every
  surface; the one check in the provider client (a refused request is not built or sent, fail
  closed when the rules cannot be read); the walk leaves refused entries out and ends the turn with
  the rule's sentence; the turn, subagents, workflow workers, compaction, titles, the vision model
  and a memory search's embedding carry the session's folder (read before each request); runs are
  checked at start, at the plan gate (refused workers shown, approval refused) and at "Continue with
  another model"; coders only with an explicit allow and the owner's words, checked again where the
  process starts; the agent cannot move a conversation out from under a rule; Settings -> Project
  rules with what is refused now and what is not covered; the report names the rule.
  Not built: blocking web search, web fetch, MCP, Telegram, media tools or the live voice model
  under a rule (listed as not covered); per-file rules.
  Built (follow-up, `memory.md` section 12): a memory keeps the project of the turn that wrote it
  (`project:` in its file, canonical); its vector is asked for under that project, so the provider
  layer's one check refuses a model the rule does not allow (the memory stays saved, is marked
  "not embedded" and is asked about again after every settings change); a memory of a ruled
  project is recalled (prompt, `memory_search`, `memory_get`, the live voice context) only into
  turns whose every model its rule allows, fail closed, with a withheld count on the Memory page.
  Built (second follow-up, `routes.md` section 12.11): one decision (`content_rule::may_receive`)
  for memories, conversations (`sessions` list/read/export/archive/move, `session_search`), skills
  the agent wrote in a project (index, `load_skill`, `/name`; the project recorded in a protected
  `skill-projects.json`, cleared only by the owner's Make general) and `tickets list` of all
  projects; fail closed; the live voice model and outside agents decide without a scope.
  Also, 2026-12-05: a workflow run's status, its `workflow_stop` and `workflow_answer`, the
  scorecard and the questions, notices and report sent to the conversation that started the run
  (`workflow_run` from another project's conversation is refused).
  Built (A-hr8low, A-h8high, 2026-12-16, `routes.md` section 12.12): every tool has a door
  (`kagent_core::doors`, a test fails for a new tool without one); in a ruled conversation a call
  that sends outside (web search and fetch, the browser, MCP, messages, calendar, places, tasks
  with a link) or gives the screen asks the owner on a card for once only, whatever the mode and
  the stored rules, and is refused with one sentence naming the rule and never the content; a tool
  with no decision does not run there; the file tools do not read KAgent's data of a ruled project
  into a turn its rule does not allow; media tools, the live voice model and the speech providers
  follow the conversation's rule before anything is sent; Telegram gets no card, answer, session,
  ticket or run of a ruled project, only "it waits in the window"; the `time` tool and
  `list_changes` give a turn the rule does not allow neither names nor summaries, only that
  something is withheld (and `undo_change` refuses such a change). Not built (cannot be covered,
  on the page): the shell, a terminal, typing and the clipboard; the screen in a conversation of no
  project and screen watch. Not verified: a real Telegram chat; a real web search under a rule;
  the live voice model refused on a real session.
  Review (2026-12-16): the card is answered by a click only; `what_changed`, `read_text` of a file,
  a record that cannot be read and the lookup for a card have no side door; the conversations
  folder is protected against the write tools.
- [x] H9 Sandboxed commands: the engine's checks run with the worktree writable, the folders
  the owner granted readable, the rest of the home folder absent and the network off unless he
  ticks it for that command.
  Built: `workflows.md` section 23; one sandbox module `kagent_core::sandbox` for the training
  validator and the checks (bubblewrap only for checks: binds at their own paths, the git folder
  read-only with a stripped config, credential files masked in grants, `--unshare-pid`,
  `--disable-userns`, `--new-session`, `--clearenv`, the scope's limits); a policy per project
  (Sandboxed by default, Not sandboxed by the owner's choice) in the protected approvals file,
  the approval covers its terms (mode, grants, network tick); approvals from before H9 stay
  valid as not sandboxed; no sandbox on the machine: a sandboxed project's checks do not run
  and the task fails with the reason; Settings -> Workflows has the Sandbox card, the run page
  the terms and how each check ran; ten escape tests through the real `bwrap` here.
  Built (2026-12-16, `workflows.md` section 29): a workflow worker's `shell` runs in the same
  sandbox (its task's folder writable, git read-only, the deny list hidden, network only by the
  owner's tick per project, the limits, ended with its command or its run; sudo and background
  refused); its file tools write only in its task's folder and never read the deny list, checked
  on what was opened; no sandbox on the machine: the command is refused and the run page says it
  once; coders in an optional files-only box per project, off by default. Not verified: the
  coders' box with the real `claude`, `codex`, `opencode` and `agy` (only a fake coder ran) and
  their logins.
  Built (2026-12-16, the review, `workflows.md` 29.2 to 29.12): no worker runs without its box,
  from its first call; a worker of a sandboxed project has only the listed tools (web only with the
  network tick), checked by a walk of every registered tool; FIFOs, devices, `/proc` and files
  over 16 MiB refused by the file tools; other runs' `.kagent` read-only and KAgent's git checks
  each worktree's gitdir; the coder box has an empty `/run`, no X authority, `--disable-userns`
  and read-only command files; a file a check names that is absent must stay absent; the gate
  runs the sandbox tests for real. Not verified: `--disable-userns` and the read-only command
  files with the real coding agents.
  Built (2026-12-16, the second review): one hardened way into a worker's tree
  (`kagent_core::gitsafe`) for every git call that can touch it, listed with a test; the gitdir
  check works for linked-worktree projects and relative paths; build outputs do not end an
  approval; the page names what still leaves the box (memory, skills, the report) and the grant
  that helps a read-only toolchain folder. Not verified: the hint with real cargo and npm builds.
  Not built: a network allow-list by host; the fork bomb and memory hog tests are described, not
  run on this machine.
  Built (2026-12-19, `training.md` the rule under Mechanisms): systemd-run no longer rewrites the
  commands it wraps (it expanded `${VAR}`, a lone `$VAR` and `$$`): one builder
  (`kagent_core::sandbox::sysrun`) adds `--expand-environment=no` for systemd 254 and later (asked of
  the binary that runs, 2 s at most, the flag when it does not answer); older ones do not expand with
  `--scope` and get the line as it is; the sandbox scope, the checks, a worker's command, the window, the reader,
  coders, llama-server, the trainer, MCP servers and the code graph go through it; tested against
  the real `systemd-run --user --scope` here (259). Not verified: a real systemd older than 254
  (only a fake version answer was tested).
- [x] H10 One task on several models: the owner runs one task once per worker, each in its own
  worktree from one base, with the engine's checks and a reviewer that does not see the worker
  names; the results side by side. Built: `specs/workflows.md` section 22; a comparison is a
  record and 2 to 4 ordinary runs (one task each), a limit for each candidate required, checks
  asked once before anything starts, neutral labels (branch `cand-<label>`, no digest, names
  removed from the reviewer's text, its own words fenced), facts side by side, "Show which
  model" off by default, Keep is a label, cleanup is the owner's button. Owner routes and the
  Runs -> Compare page only: no tool, schedule or agent route starts one. A record can be deleted (2026-12-05). Built (A-cost, 2026-12-16):
  a cost estimate before starting, from recorded runs and prices, unknown where either is missing (22.5a).

## Network guard (`specs/network-guard.md`; plan `plans/network-guard.md`, local)

Threats on the LAN through the MikroTik router, in a Network view and by live voice; blocks only by the owner, with an expiry the
router enforces. One branch and one PR for the feature, a commit per stage.

- [x] N0 The spec and the amendments of the other specs.
- [x] N1 The guard core and the hardening of the router tools: never-block set, prefix limit, expiry, caps, kill switch (off by
  default), the client's write allowlist and encoding, unblock journaled and audited, router text fenced and cleaned.
  Built: on `v0.0.3`, against a fake router only. Not verified on the real router; `kagentd mikrotik-setup` still prints the old lines.
- [x] N2 Detection rules and DNS names.
  Built: rules `guard-*` over each 5-minute bucket, the router's DNS cache every poll, the owner's trusted list first. Not verified: the rules
  and the pool list on real traffic; the `/ip/dns/cache` and `/ip/firewall/raw` fields as the real router answers.
- [x] N3 Live data, read routes and read-only tools (group `network`).
  Built: a bounded connection read (5000 rows, 20 s), interface rates, this PC's programs from `/proc`, `GET /api/netguard...`, four
  read-only tools. Not verified: a full connection table on the real router (time, field names); `network` is not in the default groups.
- [x] N4 The Network view, read-only; the router form to Settings -> Network.
  Built: view `network` (Status, Threats, Devices, Live connections on demand, Interfaces, Blocks, Lists, Top traffic), three router states
  told apart (not set up, unreachable, reachable), fixed-row window for 5000 rows, refresh only while shown, `ui show network`, the router
  form in Settings -> Network with a write-only password, old Security links redirect. Not verified: against the real router (the owner's is
  unreachable now: only that state was seen, on a mock); no vendor, traffic now, quarantine or "ended today" (the N3 routes carry none).
- [x] N5 Voice, read-only: tools, the live context line, spoken alerts (wires `watchers.spoken` too).
  Built: `network` in the default voice groups (it gives tools while the group is on for chat), the line `Network guard: N open alerts, M
  high`, high network alerts said at a pause as a fixed `[SAY]` sentence (3 in 10 minutes, then "and N more"; quiet hours keep review
  silent), `netguard.spoken` and `spokenPer10Min` in Settings -> Network, `watchers.spoken` in Settings -> Watchers. Not verified: a real
  voice session (no live test raises an alert; the queue is unit-tested), the real Gemini reading `[SAY]` word for word.
- [x] N6 Owner actions: block, unblock, quarantine, lists, reconcile; the setup command prints the new lines.
  Built: routes `POST /api/netguard/blocks` and `/quarantine` (with a dry run for the sheet), `DELETE /blocks/:id` (undo of exactly that entry),
  the lists (add, remove, replace; Trust on a blocked address asks to unblock first), device names, pause, the alert's targets and the setup
  lines; the registry is compared with the router at each poll ("ended: gone", "ended: expired", "not made by KAgent" left alone); tools
  `network_quarantine` and `network_release` (card, refused when the switch is off); the view has Block 1 hour, Block 1 day, Quarantine 1
  hour, Trust and Ignore on an alert, Quarantine on a device and Block 1 h on a live connection, a confirm sheet, Undo, the blocking switch,
  the containment check and the setup lines. Not verified: the real router (every write was a fake on loopback; the `kagent-quarantine`
  and `kagent:block-out` lines are from the plan, not the documentation); `remove-all` and `guard_pause` (the tool) were not part of N6;
  the pause is kept in memory only (a restart ends it).
- [x] N7 Voice actions with KAgent's read-back.
  Built: block, unblock, quarantine and release by voice with KAgent's sentence, the card first, only the owner's own "confirm" (or
  "approve", "potrdi") in his next utterance and the repeated call within 30 s; a "not" is a no; other words void it; a second target asks
  again; card only outside `full`, for a range, an unknown or ambiguous device, a name that is not plain and a target he did not say in
  the last 5 minutes; pipeline and `routed` click only; `guard_pause` with a plain yes. Not verified: the real Gemini (that its transcript
  of an address keeps the digits), the real router (the confirmed block in the live test is refused at the router step), Slovenian.
- [x] N8 Lockdown.
  Built: the red button of the Network view with the minutes (5 to 60, 10 by default) and a confirm sheet that says what stops (KAgent's
  cloud models and Telegram too) and what keeps working; one entry `0.0.0.0/0` in `kagent-lockdown` with the router's own timeout; a
  countdown from the router's remaining time (also after a restart of KAgent); End now removes exactly that entry; refused without the
  owner's `kagent:lockdown` rule, while the router does not answer, and with blocking off; no tool, agent token, worker or voice reaches it.
  After the review: IPv6 is cut too (`::/0` in the IPv6 list, with the owner's IPv6 rule; without it the sheet and the card say IPv6 is
  not cut, and a failed IPv6 write says only IPv4 is cut); `undo_change` acts only on its own record's row, and a lockdown ends only by the
  owner's click (End now, or Undo in the Changes list of his window).
  After the second review: the card's headline comes from both halves (cut, over IPv4 only, over IPv6 only, not cut); End now and Undo
  end both halves or say which is still on; a model's refused undo leaves the record as it was; an IPv6 entry applied after a failed
  answer is taken over; the caps count both entries; the DNS restore never turns a stream on.
  Not verified: the real router (the forward rules are from the plan; the IPv6 menu's REST paths; whether fast-tracked connections are cut;
  the format of the remaining time in a REST answer).
- [x] N9 Per-device DNS through the router's sniffer stream.
  Built: the DNS card (the switch `netguard.dns.enabled`, a device, the minutes, Watch with a sheet about FastTrack and DNS over HTTPS, a
  countdown, Stop, the names as text); the session sets the router's sniffer for one device's DNS port, accepts TZSP on UDP 37008 from the
  router's address only, keeps the question names 24 hours (200,000 rows at most), and always stops the sniffer (at its time, on Stop,
  when KAgent stops, at the next start; a stop that fails is sent again and raises an alert); a sniffer the owner runs is never touched;
  the read-only tool `dns_queries`. After the review: sessions of at most 10 minutes; the owner's own sniffer settings written back at
  every end; Stop tries again after a stop that failed; a start whose `set` never applied sends no stop; the router's text cleaned before
  the log and the journal; a failing socket cannot spin a core. Not verified: the real router (the REST shape of `/tool/sniffer`, its
  policies, its CPU cost, that FastTrack comes back after the stop, TZSP as the router sends it, whether the sniffer has a time limit of
  its own: if KAgent dies and does not come back it runs until KAgent starts again).
- [x] N10 Capture on this PC through the root helper (`priv-ops.md` section 9); class I of the allow list in code.
  Built: the helper's `net_capture` (1 to 30 s, DNS names or connections, metadata only, at most 5000 records, never promiscuous, only
  this PC's own frames, root dropped once the socket is open, ends by itself); the tool `net_capture` (asks every time, a click only by
  voice, refused from Telegram, outside agents, workflows, tasks and subagents, fenced); an old helper's sentence with the reinstall
  lines; the Capture card on the Network page; class I (`tcpdump`, `nft`, `iptables*` and the rest) refused by the allow list.
  Not verified: nothing ran as root: the socket, the drop to `nobody`, the frames a real kernel gives, the card with the real helper
  and pkexec. The owner reinstalls the helper first.
- [x] N11 The incident skill, scenarios, docs.
  Built: the bundled skill `network-incident` (look first, contain only with the owner's yes, the lockdown his own button, check it comes
  back, keep the evidence, say what is not known); the owner's scenarios in `scenarios.md`. Not verified: the skill with a real model.

## System updates, the root shell and an allow list (`plans/root-updates-allow-list.md`)

- [x] U1 System update and upgrade as fixed root helper operations (`specs/priv-ops.md` section 6): the simulation on the card, progress
  in the chat, Stop only while downloading, the confirmation rule of the owner's decision 1 (section 8).
- [x] U2 The root shell wired: the `shell` tool's `sudo` option through `shell_root` when the owner's gate file exists; refused before any
  card when off; Settings -> General -> Root (section 7).
- [x] U3 The allow list of commands (`specs/allow-list.md`): owner-only entries of one program and anchored argument patterns, matched
  on the parsed command and run without a shell; also from voice; the old shell Always rules carried over once or listed as not carried.
  Built on `v0.0.3`. Not verified: with the owner's real settings, by voice on a real session, on another distribution's `/usr/bin`.
- [x] U4 After an upgrade the health check sees the new state (it reads pending updates fresh; the result says what still waits).
  Built: U1, U2, U4 on `v0.0.3`. Not verified on a real system: every argv, a real update and upgrade, the root shell through real
  sudo; the owner reinstalls the helper first (`IMPLEMENTATION.md` section G).

## The settings screen (`specs/ui-settings.md` section 22)

- [x] UI1 Settings take over the sidebar with Back, every page fits from 360 px to full screen, a warning stays inside its bar, a close button in the main window.
  Built: on `v0.0.3`, web only. Not verified on the owner's desktop: the real main window and the close button's effect on its browser process.

## The window (`specs/shell.md` section 10.8)

- [x] W1 A window started by the daemon is put into its mode the moment it appears (a KWin script loaded before the browser), never seen with a title bar in compact mode.
- [x] W2 Nothing is shown before the page is ready (the stored theme's background first, `POST /api/ui/ready`, a 3 s timeout), a switch between widget and main window in one step, a show waits for a closing browser.
  Built: on `v0.0.3`, Brave window only (the Tauri host is not built). Not verified on the owner's desktop: a real KWin and Brave (the role `pop-up`, opacity on a real window, the flicker itself).
- [x] W3 No system frame in any mode (`specs/shell.md` section 10.9): the window asks for no decorations and a KWin script keeps the border off for its life; the main window's bar in the page drags, maximizes (double click too) and closes it, with resize edges; a switch no longer hides the window.
  Built: on `v0.0.3`. Checked on a test window of a throwaway daemon on the owner's KWin (frame extents 0 after focus changes, resize, both switches, maximize and restore). Not verified: the owner's own window and his eyes on the switch (no flash is measured only as "no opacity change, no frame change"), a drag of the main window by a real pointer, other window managers.
- [ ] W3 option for the owner: a KWin window rule ("no titlebar and frame: force" for class `kagent-app`) as a third guard; not written, it is his configuration.
- [x] T0 The Tauri spike (`plans/window-shell.md` section 6, `specs/shell.md` section 10.11): what can be measured without the owner's screen, speakers or microphone, on a virtual display.
  Built: nothing committed (a throwaway host). Measured: show/hide under 50 ms with the page kept, the microphone through the permission handler (WebKit's fake device), voice from a listen marker with no click, the `blob:` worklet under the CSP. Not verified: items 1, 2, 3, 6, 9, 10 of the plan's list on the owner's screen (look, drag, flicker on NVIDIA, echo, memory and CPU on a real GPU, the long conversation at 60 Hz); Wayland's hide and show (no frame after a show in a nested virtual `kwin_wayland`).
- [x] T1 The Tauri host `kagent-window` (`window/`), used when `footprint.windowHost` is `tauri` (default `browser`): the ticket on standard input only, navigation and new windows locked to the daemon's origin, the microphone for that origin only, no Tauri command for the page.
  Built: on `v003/265-tauri-window`. Checked on a virtual display with a throwaway daemon: the daemon starts the host with its path alone, the page redeems the ticket, full, compact and hidden, closed after the hide and started again. Not verified: the owner's screen (see T0), a real microphone, the host under the systemd scope of the real service, downloads from the page (`blob:` links).
- [x] T2 The page draws the Tauri window's bar: drag, double click, minimize, maximize, close (hide to the tray), 6 px resize edges, 12 px rounded corners on the transparent window (square maximized), the widget's top drags (`specs/shell.md` section 10.12). The page may call exactly five window commands, through a capability limited to the main window and the daemon's origin.
  Built: on `v003/265-tauri-window`. `scripts/test-window-web.py` (host faked, dark and light, 51 checks) and `scripts/test-window-x11.py` (the real host on a virtual display under `kwin_x11`, real mouse events: drag, three resizes, double click and button maximize and restore, minimize, and a probe of 31 commands: exactly the five answer). Not verified: the look of the corners on his compositor and GPU, the feel of drag, snap and double click on real hardware and across monitors, Wayland, the flicker on a resize with NVIDIA.
- [x] T3 The tray, the mode switch and the places of the Tauri window (`specs/shell.md` section 10.13): the host reports its place and the daemon keeps one per mode in `window.json` (checked like any input: bounded lines, ranges, a rate, nothing logged); a place on a monitor that is gone or a size over the screen comes back visible; the widget and the main window switch in one step (the window is see-through while it resizes, shown when the page painted); hide keeps the page and a voice session, the host ends after `windowCloseAfterSecs` unless a voice session or a waiting card needs the page; a killed host leaves the daemon able to open a new one.
  Built: on `v003/265-tauri-window`. `scripts/test-window-x11.py` 37/37 (the real host and a real daemon under `kwin_x11` with its compositor, a fake Gemini): the switch ten times with a frame check (284 frames, none with one layout in the other's size; the check catches 2 such frames when the see-through step is switched off), median 62 ms and 88 ms from the call to the new layout, places, a killed host, a hide with a live voice session. Not verified: the owner's screen and GPU (the sampler sees about 8 frames a second), a desktop with no compositor (the switch is then not hidden), Wayland (still T4's open item), several monitors with different scales, the host in the systemd scope of the real service.
- [ ] Wayland's hide and show for the Tauri host (T0 item 11: no frame after a show in a nested `kwin_wayland`).
  Built: the spike (`specs/shell.md` section 10.15, `scripts/test-window-wayland.py`, not a gate suite): in a nested virtual `kwin_wayland` today's host already hides and shows (63 cycles, 3 after 120 s hidden, 8 hidden mode switches; hide under 10 ms, first frame within 50 ms, the page kept, the microphone and a voice session live), so no window code changed; the card's sentence of what is not known and `docs/WINDOW.md` section 4 say it. Not verified: a real Plasma Wayland session (real panel and taskbar, real frame timing, fractional scaling, KWin on the real GPU, a real microphone, hours of hiding), GNOME and other compositors. The owner's checklist is `docs/WINDOW.md` section 4 (log in to Plasma on Wayland first); this item stays open for it.
- [ ] Wayland: the veil of a mode switch does not work. The host makes the window see-through with GTK's opacity, and KWin's `opacity` stays 1.0 on Wayland (measured: GTK 3's toplevel opacity does not reach KWin), so the page kept painting while "veiled" (12 to 14 frames) and the switch between the widget and the main window may show a frame of one layout in the other's size. Needs another way to hide the window during the switch (decided after a look at the real screen).
- [ ] Wayland: the widget's traits are not applied. After `mode compact` KWin reports keep-above, on-all-desktops and skip-taskbar all false (GTK 3 cannot ask for them on Wayland), so the widget is an ordinary window there. Needs a layer-shell or a KWin script, or the Plasma widget (1c below); an owner decision.
- [x] T4 KAgent's own window can be installed and switched on (`specs/shell.md` section 10.14); `app/` is removed (its icons are in `assets/icons/`). The Brave window STAYS the default: the owner has not seen the new window yet and switches it on himself (`docs/WINDOW.md`).
  Built: on `v003/265-tauri-window`. Settings -> Desktop and apps -> Window (Brave, or KAgent's own window; says when it is not installed with the exact build command, what is not known yet, "Switch now"); the way back (two ends within 30 s of the start: the browser opens, one toast, the setting stays); `desktop-integrate.sh` links the program and installs its entry and icon, `--uninstall` removes them; the Plasma widget's Open posts to `/api/ui/window` (no token in an address, a test greps the repository); the switch race (a frame of one layout in the other's size) found and fixed: the host shows only when it has its new size and the page painted that layout, the ready names its layout, two switches never run at once. Not verified: the owner's screen, the Plasma widget's QML in a Plasma session (only its braces and the call were checked; no `qmllint` here), the installer on the real home, a real second start failing (a stand-in host), Wayland.
- [x] The mic worklet sends 16 kHz at any AudioContext rate (`web/src/voice/resample.ts`: area averaging by the real ratio with the state kept across blocks; it decimated by `round(rate / 16000)`, so a 44.1 kHz context sent 14.7 kHz labelled 16 kHz).
  Built: `scripts/test-resample.mjs` (22 checks at 44,100, 48,000, 16,000 and 96,000 Hz: 16,000 samples a second within 0.1 %, a 440 Hz tone stays 440 Hz, the output does not depend on the block size, no click, 48,000 Hz is the mean of 3 as before, a 12 kHz tone is attenuated). Not verified: a real microphone at 44.1 kHz (the speech was never heard by Gemini or a speech-to-text provider in a test).
- [x] `<data>/window-profile` is known to the growth sweep (no trim, no `.tmp` rule) and made with mode 0700.
- [x] The voice update that was confirmed many times and never ran (2026-12-06, `specs/priv-ops.md` sections 6.7 and 8): an older helper is refused before any question; a run answered by a click tells its result; a void question says why and gets a fresh card.
  Built: on `v0.0.3`. Not verified: a real live model, real voice and the reinstalled helper. Owner: reinstall the helper (priv-ops.md 6.8); decide whether a plain "yes" may confirm an update by voice.

## Orchestration hardening

Eight small rules for workers and workflow runs, found by comparing `specs/workflows.md`,
`agents.md` and `agent-loop.md` with how another multi-session coding-agent app
coordinates work. OH-1 to OH-5 and OH-8 are built (spec: `specs/workflows.md` sections 25 and 27, `agent-loop.md` B.4); the plan
with the how, "Done when" and a decision for the owner per item is
`plans/orchestration-hardening.md` (local, git-ignored). The owner decides what goes into the next milestone. OH-1 to OH-3
first, OH-6 and OH-7 only if the owner decides on the GitHub access they need.

- [x] OH-1 Message discipline in the mailbox: an acknowledgement-only or repeated message
  is refused; after 2 round-trips on a task with no state change the next message is
  refused and the orchestrator decides or asks the owner.
  Built: on `v003/263-orchestration-hardening` (`workflow/talk.rs`, the new tool `workflow_message`, cap 2 by the owner's decision). Not verified: a real model's messages.
- [x] OH-2 Relayed owner text is verbatim and marked: the orchestrator passes the id of an
  owner message, the worker sees `[owner said, verbatim]` with the exact text; an unknown
  or edited id is refused, never replaced by a paraphrase.
  Built: the same branch (`workflow/relay.rs`); messages have no id a model sees, so `owner_ref` is an exact excerpt of one owner message of the conversation and the whole message is relayed. Not verified: a real model quoting exactly.
- [x] OH-3 A closed action list and a write-set per task (`may_change`, `actions`),
  enforced by the engine; parallel tasks with overlapping write-sets are refused at plan
  time.
  Built: the same branch (`workflow/writeset.rs`, `writeset_check.rs`, `agent/children/write_guard.rs`, the Plan tab line); `write_set: required` on the shipped plan-implement-review, `commit: true` a definition switch. Not verified: a real model planning write-sets, the real `write_file` and `shell` (tests use stand-ins), a coding agent as implementer.
- [x] OH-4 A reviewer's findings are answered one by one (`fixed`, `partly`, `declined`
  with a reason); a declined finding is resolved and not reopened without new evidence;
  the reviewer gives risk, impact and attention with a concrete why and never a pass.
  Built: on `v003/277-hardening-2` (`workflows.md` section 27; `workflow/findings.rs`, `answers.rs`, `review.rs`, `verdict.rs`, the owner's Reopen, the findings on the Plan tab). Not verified: a real model or a real Claude Code or Codex keeping the answer shape, a real reviewer giving evidence.
- [x] OH-5 The states a report may claim come from recorded facts (edited, checked with
  command and counts, committed, pushed, merged by owner); idle is not done; the owner
  hears one outcome, not routine progress.
  Built: the same branch (`workflow/ladder.rs`, `ladder_words.rs`: the report, `workflow_status`, the end notice, the desk's outcome and the ticket's note; the ladder on the Plan tab). Not verified: a real worker's test commands (the tests use the stand-in `shell`), a coding agent's own commands (not read), voice saying the outcome.
- [ ] OH-6 A readiness loop for an open pull request (needs the owner's GitHub access): a
  polled state block and a closed list of authorized actions, feedback and logs as data,
  failing checks fixed at the source, never merges.
  Built (`specs/pr-readiness.md`, security work): the owner clicks Watch on a finished run and types the pull request number or link (it must name the repository and branch KAgent pushed); KAgent reads the state with the owner's own `gh` login and tells him once when it is ready or what is in the way; it only reads (never merges, pushes, comments or approves) and is off by default (`workflows.prReadiness.enabled`, protected). Four fixed `gh` shapes, every one naming `github.com`, checked again before each spawn; a cleared environment; the GraphQL query a constant pinned by its hash; at most 120 calls an hour, 2 minutes per watch, back-off to 30 minutes, a pause at 12 errors, the call times kept across a restart; "no required checks" told apart from unreadable; text from GitHub is data and never shown to a model; the verdict is made by code (blocked, waiting, ready, paused). Not verified: everything ran against a fake `gh` only: the real `gh`, `-R github.com/<owner>/<name>` and `api --hostname github.com graphql` as a real `gh` takes them, the JSON it prints, its exit codes and stderr phrases, a login in a moved `GH_CONFIG_DIR`. The item stays open for the owner's check: `env -i HOME="$HOME" PATH="$PATH" XDG_CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}" XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" gh auth status`, then one real pull request. Not built: acting on a feedback (it tells, never fixes), a repository at another host.
  Built, the first half of the loop (`specs/triggers.md`, security work): event triggers. A pull request that changed (or a run that ended) starts a workflow the owner approved by its hash; the event is a closed record a worker reads only as fenced data, and a receipt written before the start keeps one event to one run. Not verified: a real `gh` and a real repository. Still open here: the shipped workflow that brings a pull request to ready, with its closed list of actions.
- [ ] OH-7 Dependent tasks as a stack of branches: one branch per task, based on the
  parent after it committed, git changes only in the owning worker, lease-guarded pushes,
  outside values validated before a shell.
  Built (the close-out, 2026-12-23, `workflows.md` section 27 and the ladder): a task reaches the `pushed` rung of its ladder only when KAgent's own push record holds a finished push of that task at the commit the ladder records, never from a worker's words; the closing sentence follows the record ("Nothing was merged.", a push at another commit named as such, "Nothing was pushed or merged." only when the record holds none). Not built: the stack of branches itself (one branch per task based on the parent, lease-guarded pushes). Not verified: a real push; the Ladder view by eye.
- [x] OH-8 Check before repeating an action that may have worked: `unknown_outcome` results
  with an idempotency key, a repeat refused until the lookup ran, a partial read never
  reported as empty.
  Built: the same branch (`agent-loop.md` B.4; `agent/outcome_guard.rs`; `tickets` add, `calendar_change` add, `router_block_ip`, MCP tools not marked read-only; `calendar_events` incomplete). Not verified: a real slow service (Google, the router, an MCP server), a real model looking up before it repeats.

## Fork a conversation, edit a sent message

Spec: `specs/fork.md`. The description and the decisions for the owner are in
`plans/fork-and-edit.md` (local, git-ignored).

- [x] FK-1 Fork from a message into a new conversation, after a dialog that asks for its name.
  Built: on `v003/253-fork` (`session/fork.rs`, `kagentd/src/fork_api.rs`, `web/src/components/fork/`, `scripts/test-fork-web.py`). Not verified: a fork of a conversation with a live voice session.
- [x] FK-2 Edit a sent message and continue from it (an edit forks, the old conversation is kept).
  Built: on `v003/253-fork`, the same files; the old conversation is renamed "(before edit)". Not verified: a real model's answer after the edit.

## Factory flow (`specs/factory.md`; plan `plans/factory-flow.md`, local)

From a spoken wish to finished work, as a line: intake, desk, build, return, learn. One branch and one PR per part.

- [x] 1 Tickets that are ready: `kind` (note, project, machine, self), `project` by name, a computed `ready`, an unready ticket refused with one question per missing item and nothing stored, `context` attached by the daemon (redacted, untrusted), the owner's answers kept verbatim.
  Built: on `v0.0.3` (`tickets.md` section 13). Not verified: with a real model and a real voice session (the interview that asks the questions is part 2); a real `projects.json`.
- [x] 2 The interview in chat and in the Tickets view ("needs N answers").
  Built: on `v003/271-factory-interview` (`factory.md` section 8; `tickets/{interview,tool_add,context,http}.rs`, `ask.rs` options 1 to 12, `web/src/views/Tickets/{NewTicket,Needs}.tsx`, `scripts/test-tickets-interview-web.py`). Not verified: a real model following the card text of the refusal (only a scripted one did), the chat card with a real conversation in the window, the daemon route `POST /api/tickets/check` behind the real token (the UI suite ran it against the mock with a stand-in of the rule).
- [x] 3 `hand_off` and the voice tool set without the orchestration tools (hide and enforce; the recorded session `cf7e90a7` replayed).
  Built: on `v003/266-factory-handoff` (`factory.md` section 4; `permission/voice_work.rs`, `live/hand_off/`, `tickets/{voice,desk}.rs`). Not verified: a real Gemini live model (its use of `hand_off`, the questions spoken, a subject change heard in real speech); the desk seam starts nothing yet (part 4).
- [x] 4 The desk: a plan run from a ticket, the plan back on the ticket, go starts the workflow.
  Built: on `v003/267-factory-desk` (`factory.md` section 5; `tickets/desk/`, `workflows/implement-review-ticket.yaml`, the Plan block of the ticket's pane, Settings -> Coding agents -> Ticket plans). Not verified: the real `claude` writing a plan in plan mode and building it (only a fake script ran), a real reviewer model, the spoken go (part 5 wires it).
- [x] 4b The team: roster, assignee per task, the reviewer is another worker.
  Built: on `v003/269-factory-team` (`workflows.md` section 26, `factory.md` section 7; `workflow/{team, team_gate, team_run, join}.rs`, the guard's `commit-tree` and `update-ref` forms, `workflows/team-ticket.yaml`, `desk.build` and the choice beside Go, the Who column, Reassign and the run's branch on the board). Not verified: the real Claude Code, Codex, OpenCode or Antigravity programs (fake launchers and a fake `claude` script only), a real local model as a member, a team run on a large repository.
- [x] 5 The outcome message and the return to voice, toast and "while you were away" (needs part 0, the facts file on injecting context into a live session).
  Built: on `v003/268-factory-return` (`factory.md` section 6; `tickets/outcome/`, `live/returns.rs`, `live/hand_off/subject.rs`, test-live scenario `return` in `scripts/live_return.py`). Not verified: a real Gemini live model (whether it says the outcome in its own words at the pause or stays silent, whether a resumed connection keeps a frame sent before a roll, `interactionStatus` of the thinking models), real speech for the spoken go, the toast seen in the window.
- [x] 7 The session review as a job and its findings view (`kind: self`, `backlog`, not ready: the owner accepts each).
  Built: on `v003/273-session-review` (`factory.md` section 9; `crates/kagentd/src/review/`, `tickets` tool `review`, `settings.review`, the Tickets view's Review mode, Settings -> Coding agents -> Session review, `scripts/test-review-web.py`). Not verified: the real `claude` reading an excerpt and answering the JSON (a fake script only), a review of real sessions; the weekend schedule is part 8 (`Review::review_sessions`).
- [x] 8 The self queue (weekend plans only) and its security bar (worktree, never the running daemon, a `security` ticket only on the owner's word).
  Built: on `v003/274-self-queue` (`factory.md` section 10; `crates/kagentd/src/self_queue/`, the built-in task `task_self_queue` of kind `self`, `Run.selfBranch` in the core, `settings.selfQueue` OFF by default, the `tickets` tool's `plan_todo`, Settings -> Coding agents -> Self queue, the per-ticket "who builds it" and the check after a self build on the Plan block). Not verified: the real `claude` planning and building KAgent (only the fake script ran), a real weekend on the owner's machine (sleep and wake), the reserve against Claude Code's real limit messages (KAgent cannot read the share used), `plan_todo` said to a real live model.

- [x] 6 `scripts/gate.sh` and the engine running it (fails on a planted `#[allow]`).
  Built: on `v003/272-gate` (`factory.md` section 11, `workflows.md` section 16.9; `scripts/{gate.sh, gate_clippy.py, gate_suites.py, gate-known.txt, test-gate.sh}`, `workflow/checks/gate.rs`, the check `gate` of `workflows/implement-review-ticket.yaml` and `team-ticket.yaml`, `runs/tickets.rs`, the gate's lines on the run page). The old clippy findings are fixed except 14 functions of 8 or 9 parameters (`scripts/gate-known.txt`, each with its reason; the gate fails on a finding not listed and on an entry that no longer occurs); `format` is left out (no rustfmt configuration keeps the long-line style: 16787 hunks, 1790 files with `max_width = 400`); the suites that were red on the tree were out-of-date test data (steering, media, usage page, vision) or real page faults (two native selects, Select now). Also built (2026-12-16): a `window` step (the `window/` host crate: its tests and clippy, left out with the reason when the GTK and WebKit headers are missing). Not verified: the engine running the gate in a real desk build of a real project (the approval card and the sandbox terms for `cargo` and a browser: only fake scripts ran), the gate on a clone of another machine, `format`.

- [x] Machine research by Claude Code (`coders.md` section 14; plan `plans/claude-code-machine-research.md` parts 1 to 4): the profile `claude-research`, a run token read-only and dead with its run, the desk researches a `machine` ticket.
  Built: on `v003/275-claude-research` (`coders/research.rs`, `agent_api/{run_tokens,research}.rs`, `AgentCaller.no_card`, `tickets/desk/plan.rs`, Settings -> Coding agents -> Machine research, the ticket's Research block). Not verified: part 5, the real `claude` on a harmless question (the subscription's login under `--restricted`, the real limit line); a real chat model picking the profile.


- [x] 9 `WHATS-NEW`: a generated guide of what changed, answered from the file.
  Built: on `v003/276-whats-new` (`whats-new.md`; `scripts/whats-new.py` makes `docs/WHATS-NEW.md` and the bundled skill `whats-new` from the commit subjects and the Built lines, with `docs/whats-new-corrections.json`; one working rule in the prompt; the user guide `docs/GUIDE.md` linked from the README and Settings -> About). Not verified: a real model choosing the skill for "what is new" in English and Slovenian (a scripted model only; the gated Ollama scenario was not run), a real voice session asking it, the wording for a reader who does not program (read by the builder only). Nothing runs at a merge: the owner runs the command in `AGENTS.md`.
- [x] What's new in the app, part 1 (plan `plans/plan-whats-new-view.md`; `whats-new.md` sections 2, 7 and 8): the list is made from entry files in `docs/whats-new/<version>/` (not from the history), a Settings section "What's new" after About shows it, the gate step `whats-new` keeps it current.
  Built: on `v003/315-whats-new-view` (`scripts/{whats-new.py, whats_new_entries.py}` make `docs/whats-new/list.json`, `docs/WHATS-NEW.md` and the skill, `--check` and `--draft`; `scripts/gate.sh` step `whats-new`; `crates/kagentd/src/whats_new/` and `GET /api/whats-new`, `whatsNew` in `/api/state`; `web/src/settings/sections/WhatsNew.tsx`, `whatsNew.ts`, `whatsNewNotice.ts`; `ui show` knows `about` and `whats-new`; `scripts/test-whats-new-web.py`). Review fixes: the branch rule reads this repository's subjects and takes a `no-entry/<name>.txt` for a branch that adds nothing a user sees, works from the fork point and counts only an entry file of the branch; one table of refused text with a shared fixture in the generator, the daemon and the page; the daemon never answers an error for the list. Not verified: the page by eye in both skins, the toast after a real upgrade (two `install.sh` runs of different versions), the pictures (none yet: part 2), `GUIDE.md` on GitHub, the Tauri window, a real model answering "what is new" with the version.
- [x] What's new in the app, part 2 (the showcase): `take-screenshots.py --showcase` scenes against the mock, the 26 entries of v0.0.3 with their pictures, the lines trimmed to those without an entry, the guide's happy flows.
  Built: on `v003/322-whats-new-showcase` (`scripts/showcase/`, 8 files of scenes that borrow the routes of the UI suites, run by `take-screenshots.py --showcase` against the stand-in, 1000x680, 256 colours): 30 entries of v0.0.3 (28 new), 30 pictures in `web/public/whats-new` (1.07 MB), `version.json` 82 -> 53 lines with a test that no line repeats an entry and one that every picture has a scene, and section 11 of `GUIDE.md` with the guide check in `test-whats-new.py`. Without a picture (at most 30): voice-confirm, voice-ticket, llama-models.
  Not verified: the pictures by the owner's eye in the real page; the embedded list through the daemon (`cargo test -p kagentd whats_new::` and `test-whats-new-web.py` need a daemon build that this part did not run); the pictures on GitHub.
  Built (round 2, `docs/specs/whats-new.md` section 9): 41 pictures in `web/public/whats-new` (was 30), up to 60 allowed (110 KB each, 2,000,000 bytes in all), one documented command makes an entry's picture (`KAGENT_SHOTS=<id>-1 scripts/take-screenshots.py --showcase`); new scenes for the llama.cpp setup, the models and the Move, the Disk card, instruction-file import, held captures, the Telegram line, worker signals, the pushed rung and PR readiness; ten entries have no picture on purpose (the handover skill, the two local-chat entries, the Slovenian OCR, the two Plasma widget entries, sheets and slides, the subagent overwrite, the two voice entries). Not verified: the pictures by the owner's eye (three are weak by the builder's own judgment: the llama setup picture cuts its heading behind the sticky header, the import picture shows two of four files, the worker-signals picture is the whole ticket list), the light skin, the scenes against a real daemon.
- [x] Re-run with the same pins (the owner's plan `plans/opensoftwarefactory-practices.md` rows 9, 10, 11 and 14): every run records the hash and content of its workflow, the profile, prompt and model of each worker and its checks; a button starts a new run from the record, not from today's files.
  Built: on `v003/283-rerun-and-leftovers` (`workflows.md` section 28; `workflow/{pins,rerun}.rs`, `runs/pins.rs`, `POST /api/runs/:id/rerun`, `GET /api/runs/:id/pins`, the Pins card of the Overview tab, `scripts/runs_pins_web.py`). The owner's click only, the same approvals as any new run, nothing taken from the old run; a model, a profile, a folder that is gone is named and nothing starts; an old run without pins says so and has no button; a prompt that looks like a secret is recorded as a hash only. Not built: pins of the engine's own brief texts (the program's version names them), a diff between two runs' pins. Not verified: a re-run of a real run with a real provider and a real coding agent (fakes only), the owner's window after the update.
  Review of the re-run (`workflows.md` 28): permissions come from today's profile and only the prompt and the model from the record (per-field table in 28.1); the pins are signed with a key of the daemon (`<config>/runs.secret`) and `<data>/runs` is protected (28.5); the project's rule judges the pinned model; a secret in any text of a coder profile stays out of the record. Not verified: the signature against a hand edit made by a real agent with the real file tools (the protection table is tested, not a live session).
- [x] The reader's Chrome leaves no empty folders in `/tmp`: a temporary folder of its own per browser, removed at every end (`web.md` section 8, `web/reader/scratch.rs`). Not verified: a real Chrome crash (a stand-in browser that ends at once was used), the real Chrome's own temp names.
  Review: a dropped browser is waited for before its folder goes, and the folder of a visible window still in use stays through a daemon stop and a sweep (`.in-use-by`, `web.md` section 8).
- [x] `scripts/gate.sh` has a `window` step for the Tauri host crate (tests and clippy), left out with the reason when the GTK and WebKit headers are missing (`factory.md` section 11.2). Not verified: a machine without the headers (a stand-in `pkg-config` that finds none was used).

  Review: the step is left out only when it wrote its own reason (`scripts/test-gate.sh` 8c); any other exit code is a failure.

## Ticket autowork (plan `plans/plan-ticket-autowork.md`, local)

A ticket you move to todo starts work by itself and reports on Telegram. One part, one branch and one PR.

- [x] 1 The desk leaves `building`.
  Built: on `tickets/desk-leaves-building` (`factory.md` section 5.4; phase `built`, `tickets/desk/built.rs`, `Run.desk`). Not verified: a real build with the real `claude` in the running program.
- [x] 2 A model per coding-agent step; the desk's plan and build models.
  Built: a coder step of a workflow names its model, and `desk.planModel`, `desk.buildModel` and `desk.securityBuildModel`, with the
  plan's recommendation shown before Go (`factory.md` section 5; #378). Not verified: the real `claude` (model names and output
  format are from documentation).
- [x] 3 The trigger: who moved it, a persisted queue, limits (security work).
  Built: on `tickets/todo-starts-plan` (`factory.md` section 12; `tickets/mover.rs`, `tickets/desk/auto.rs`, `queue.rs`, `pump.rs`, `limit.rs`; `desk.auto`, off by default). Not verified: a real move with the real `claude`; the switch, Pause, Resume and Start came with part 8 (below).
- [ ] 4 A workflow per ticket, project and default. 5 The five shipped ticket workflows. 6 The plan check before the owner.
- [ ] 7 Telegram: tells (7a), then Go, Changes, Drop and Start (7b).
- [ ] 8 The window. 9 Trivial tickets.

  Built (part 8, on `tickets/autowork-window`, `factory.md` section 12.11): the desk's state and the reason a ticket does not start on cards, rows and the pane; "No kind" with a one-click kind; quick add in a project opens the form; the To do column's line; the switch in Settings -> Projects; the queue with Pause and Resume; Start and Stop on a ticket; Move to project for an Inbox ticket. NOT built of part 8: the workflow picker, "the models that ran", the plan check's findings. Not verified: a real daemon with the real `claude`, a real phone.

## Local runtime: llama.cpp instead of Ollama (v0.0.3; plan `plans/llama-cpp-switch.md`, local)

Ollama is replaced completely by llama.cpp's `llama-server` in router mode (the owner's decision, 2026-12-18): KAgent runs one router and is its client; a router on another machine is the same provider type. One branch and one PR per part, stacked; Ollama keeps working until part E. Facts: `plans/facts-llama-server.md` (documentation of build b13435), `plans/facts-llama-router-observed.md` (the router as observed), `plans/llama-cpp-measurements.md` (speeds).

- [x] Measure on the owner's machine (no product code): Qwen4-35B-A3B UD-IQ4_XS and Qwen3.8-27B on one and on two RTX 3060 12 GB, and the router's behaviour on a switch.
  Measured (2026-12-18 and 2026-12-19, llama.cpp b13435, Vulkan): Qwen4 all on two cards about 61 tokens per second (28 on one card), 128k context loads, a warm cached turn 0.6 to 0.7 s; the router switches models on a request's `model` name with every per-model flag from a presets file. Not verified: answer quality, tool calls with KAgent's real prompt (two simple tools only), embeddings in the router, a router on another machine.
- [x] P0 `llama-server` set up by KAgent on the owner's click (`local-models.md` section 13F), or installed on PATH by the owner.
  Built: on `v003/324-llama-setup` (parts one and two): the machine and the choice of backend (CUDA 12.8 or 13.5, Vulkan, CPU; `nvidia-smi` and the Vulkan loader read as data), the release as data (names and addresses built, the digest GitHub publishes or the pin for b13435, never "trust on first use"), the guarded unpack (links only to a bare name inside the archive, one open file hashed and unpacked), install and proof in `<data>/llama/` with a swap by rename and recovery at start-up, the lookup (KAgent's build first, checked again at every start, the router runs in the build's folder with the allow-list environment); the routes (dry run with a plan id, apply by id only, rollback, remove, `llamaSetupChanged`) on the owner-token router only with a registry test; the router start and a one-token load test after the install, `models.routerAtStart` only when ticked; update stops KAgent's own router first; foreign llama-servers are shown with the stop command and never touched; Qwen4's CUDA-measured flags (`batch-size 2048`, `ubatch-size 256`, `spec-type draft-mtp`); the card "Set up llama.cpp" on the Local models page.
  Not verified: a real download from GitHub, the real archives' listing and `--version` text, a real llama-server, real CUDA, the page by eye on a real daemon, `nvidia-smi --query-compute-apps` (no sample recorded). The owner's checklist is section 13F.11.
- [ ] I Why the same command gives 61 or 36 tokens per second while other programs run: the cause named with a run that turns it on and off, and the setting that avoids it.
  Found (2026-12-20): a fully busy CPU. Qwen4 on two cards gives 70 to 74 tokens per second on a quiet machine, 63 to 66 with 16 busy threads, 19 to 41 with all 32 busy (`bench-llama/diag/load.sh 32 60` turns it on); low priority (`nice`) does not protect it, and no `llama-server` flag helps. Open: builds and tests that KAgent starts as tool calls are capped at 16 jobs while the local model serves (where they start is not yet read in the code); the steady slow periods of 2026-12-19 did not come back and are not explained; keeping the cards' clocks up needs root and is not measured.
  Built: the probe kit (`scripts/llama-probe.py`, `local-models.md` section 13G; nothing in KAgent calls it): three short completions to a local `llama-server` with the GPU, CPU, load, swap and temperature facts around them, one labelled run per condition, and `--report` compares labels with `quiet` and names the condition with the largest effect (or says none is named under 5 percent). The cause is not named yet: the owner runs `python3 -I scripts/llama-probe.py --server http://127.0.0.1:8080 --label quiet`, then one run per condition, then `--report`, on a quiet machine with both cards, and what the router answers to a bare `/props`. Not verified: a real `llama-server`, a real GPU, `nvidia-smi` sample text (from the documented format, not recorded).
- [x] A The router as the local runtime (`specs/local-models.md` section 13 rewritten): the presets file written from the library and the machine's cards (the Vulkan card order is not nvidia-smi's), one router process with a key file, a memory margin, idle sleep and a disk prompt cache, the provider `local` with its wait for a model load and one retry, loaded / sleeping / loading / failed with Load and Unload on the Local models page, and the template for a router at another address.
  Built: `local_models/presets.rs` and `router_presets.rs` (the presets file from the library, written 0600, the options this binary lacks named once), `router_cards.rs` (cards matched to Vulkan devices by name and free memory), `router.rs` and `router_proc.rs` (one router started at the first local request or with `models.routerAtStart`, the key in `<data>/models/router.key` 0600 and never on a command line, a restart when the presets change and nothing is in flight, crash restarts after 2, 10 and 30 s then failed, TERM and 40 s before KILL), `router_view.rs` (the router route, Load and Unload, the status on each library row), `kagent-providers` `router.rs` (the provider `local` reached through the daemon's hook, at least 180 s for the start, "loading <model>" once, one retry after 4 s, an unknown model named), the `llama-router` template with "This is my own machine", `footprint.promptCacheMaxMb` and the `prompt-cache/` store, the Local models page without Ollama. After two reviews: the live address reached by every caller (a walk of the source checks it function by function), the key only for the child that holds the port, `llama-server` and `systemd-run` only from places nobody else can write, stable preset ids that survive a damaged file, a restart for changed presets bounded at 120 s and ended by a stop or a crash restart.
  Not verified: a real `llama-server` (not on PATH here; the gated test `gated_the_real_router_starts_lists_its_presets_and_stops` needs `KAGENT_IT=1` and the binary), the format of `--list-devices` (assumed, not documented), a real model load, crash or sleep, a router on another machine.
- [x] B Models without Ollama: the catalog by Hub repository and file with the measured flags (Qwen4 UD-IQ4_XS first), downloads through KAgent's own downloader with shared shards linked, installed and removed as files, and embeddings (first the test whether the router serves them next to a chat model).
  Note: embeddings through the router are their own item below (the measurement first). The stage is built and merged; what is left is only the checks on the real Hub (listed in "Not verified").
  Built: `config/local-models.json` with `engine: "llama"` entries named by Hub repository and file, their measured flags and `needs` (Qwen4 35B-A3B UD-IQ4_XS first, Qwen3.8 27B UD-IQ2_XS), checked at load (`local_models/catalog.rs`) and written into the presets for exactly that file; `download_split.rs` (a split model as one row per shard through the existing downloader, size and SHA-256 per shard from the Hub) and `shards.rs` (`<data>/models/shards.json` 0600: a checked shard already in the models folder is hard linked, never followed out of it); `catalog_install.rs` (installed is every file in the library, a split model with a missing shard has no preset, `DELETE /api/local-models/catalog` unloads from the router first, then deletes only the entry's files, a shared shard keeps the other model); the card "Models for llama.cpp" on the Local models page.
  Not verified: the repository paths and checksums of the two entries against the live Hub, a real split download, a real router loading a hard-linked shard, embeddings through the router (not built: waits for the measurement).
- [x] C The callers: screen watch and the markets reader through the provider layer, `keep_alive` and the keeper gone, the training host and eval through the router, health cleanup by model files, and a test that the prompt prefix stays the same between turns.
  Built: on `v003/318-llama-callers` (`local-models.md` section 13C): a model's projector in its preset (`projector.rs`, the folder rule) and the `vision` role only with it; screen watch and the markets reader ask a router model through the provider layer with the frame as an image part and a JSON schema (`local_models/ask.rs`), the frame refused at the look unless the model is local, Ollama's models first until E; a request to a router never asks the keeper or carries `keep_alive` (the field and the keeper stay for Ollama until E; the router's idle sleep lets its models go); the training's trained model served by the router under its preset id and unloaded after, the base by the student's id; the Disk page's models by file, a split model list only, a preset a setting names in use, the prompt cache listed and never offered; a test that two turns share the request's start byte for byte.
  Not verified: a real router reading an image with a projector from a preset and following a JSON schema, two models of one folder sharing a projector, a real trained model in the router; the one-off 30 s keep and the unload after a scheduled task have no router equivalent (not built).
- [x] D Migration of an existing install: backup first, Ollama's models added to the library by path from its manifests, `ollama::` references rewritten or reported, the `ollama` provider disabled, memory embeddings kept only when proven equal.
  Built: on `v003/323-llama-migrate` (`local-models.md` section 13D): Ollama's store read as data (both manifest trees, manifest lists by runner, split models ordered by their `split.no` keys, nothing followed through a link, digests checked, limits on every count); the preview on the Local models page (every model with what happens and why, every reference in the settings, profiles and workflows, project rules, the provider, the owner's values that are not carried over, the free space for copies); apply from the owner's click only (the backup in a 0600 run folder, a write-ahead journal, files by hard link into `from-ollama/` checked by inode, a copy only with the tick, the router's real ids, a load test with one token before any reference moves, never `memory.embeddingModel`, the provider off only when nothing names it); undo of the newest run (the last copy kept unless ticked), cancel, continue, an interrupted run found at the start; `scripts/embed-compare.py` for the owner's measurement. Not verified: a real Ollama store and a real llama-server (fakes from documentation only); the owner's checklist is section 13D.10.
- [ ] Memory embeddings through the router: run `scripts/embed-compare.py` on this machine (local-models.md section 13D.9), write the output to `plans/facts-embeddings-router.md`, then an embedding preset and the switch (default: re-embed once).
- [ ] E Ollama removed: the native adapter and its api type, pull, register and keeper, the fake and its seam, the texts of the window, the tests and scripts moved to a fake router, the docs and specs. The only one-way door.
- [x] The conversation with a local server (diagnosis of 2026-12-23, `local-models.md` section 13E; `plans/diag-conversation-handling.md`, local): the requests to a llama.cpp server now match what the server and the model's chat template expect.
  Built: on `v003/325-local-conversation`: a 200 stream that carries an error, or an answer cut at the output limit (it names the limit and `maxOutputTokens`), fails the turn with its reason; an empty or thinking-only 200 is an empty answer again, so the loop asks once more as before (`openai_chat.rs`, `NO_ANSWER_THOUGHT`); the window and output limit of a server on this machine from its `/props` (`server_facts.rs`, only a loopback IP literal or `localhost`, no redirect, numbers range-checked) under a modest last-resort default rule (32,768 / 8,192: a rule that names the model wins), over by the owner's values, the history budget unchanged except where it left nothing (then at most a quarter of the window is reserved), llama.cpp's full-window 400 compacted and retried after the server is read again; the model's reasoning stored (`Message.reasoning`), counted and sent back as `reasoning_content` only for a server whose template keeps it (`replayReasoning`, off for every other provider); the levels a server reports (`off`, `low`, `high`, `xhigh`) instead of the catch-all's; assistant messages in a row merged and empty messages left out for every chat completions provider (a well-ordered conversation gives the same body: golden test), a note kept from splitting a call from its results (a second line of defence behind `sanitize_history`). Tests use a fake llama-server on loopback (`client/tests_llama.rs`).
  Not verified: a real llama-server and the real Qwen4 / Devstral templates: whether this build takes `reasoning_effort: "off"` (else `chat_template_kwargs`), where `/props` carries the levels and the preserve flag, whether replaying the reasoning of all earlier steps (as built) beats only the current turn's, a router's `/props?model=` shape (and for a model that is not loaded), where `supports_preserve_reasoning` sits in `/props`. Not built: the daemon time note only at turn start for a local model (fix 6 of the diagnosis, low effect), a window read at daemon start (the first request after a daemon start, and every request of a turn that started before the read, run on the default rule).
  Built (follow-ups, 2026-12-23, `local-models.md` section 13E): the window and output limit of a local server are read at daemon start with a request that never names a model (a bare `/props`, so a router cannot be made to load one; kept only when it carries a window, loopback only, 3 s), so the first turn is sized by it; a local model is told the time once per turn and again after an hour, so the server keeps its prompt cache (cloud models unchanged). Not verified: a real llama-server, what a router answers to the bare request, the prompt-cache saving of the time note measured on a real server. Not built: a llama server on the LAN or an owner's router at a private address does not count as local for the time note (the owner's call).
- [ ] The models folder (`specs/models-folder.md`, plan `plans/plan-models-folder.md`, local; security work): every model of every kind (local LLM files, speech, OCR data, trained models, the trainer's base models) is loaded, downloaded and used only inside one folder, a default in the home folder or the one the owner picks in Settings (meant for another partition that can be unmounted), through one guard that a source walk test enforces.
  Built: the folder pinned by a mark file (`kagent/.folder-id`) plus device and inode, four states (ready, missing, changed, unsafe) asked at every use, KAgent writes only under `<folder>/kagent/` and never changes another program's file, a router given a private empty cache (`router-no-cache`, `router-xdg`) and only the ids of KAgent's own presets and stopped when the folder is not ready, the same file downloaded once, Move (plan, start, status, cancel; a journal with recovery at start; a link or a copy checked by hash, never replaces a file; Remove, Add from disk and Prepare wait for it), "Find duplicate model files" on the Disk page (read only), no new models pulled into Ollama's own store, the follow-ups of the second review (the Move plan skips a nested folder, the pages do not walk the old folder on every load, trained models arrive through a temp name inside their run), the Settings card.
  Not built: the file system UUID in the pin and the repin card that shows the disk's identity (mark, disk name, count of files), duplicates in other tools' stores (Ollama's blobs, the Hugging Face cache), POSIX ACLs (the trust rule reads mode bits and owner only), a speech or OCR model that lives under `<data>` shows "not installed" until a Move.
  Not verified (fakes and temporary folders only): whether the real llama-server writes anything into `router-no-cache` or `router-xdg` by itself and which other cache variables the real build reads (the router's `--models-preset` listing the cache, `--offline`), a real unmount and remount, a real second disk (a copy across file systems ran only through a test switch, EXDEV only simulated), real model sizes and timing, Piper's and whisper.cpp's real file opens. The owner's checklist before the first Move is in `plans/run-files/pr-334-models-folder.md` ("For the owner before the first Move": `findmnt`, `namei -l`, `getfacl`, an inventory with hashes, no download or training during the Move, an unmount test).
- [ ] Later: a CUDA build measured against Vulkan on the two cards (it only swaps the binary).

## Hardening of the December batch (v0.0.3)

Small security fixes found by reviews of the work above, each with its own spec text and tests.

- [x] Write-path races (`specs/tools.md`, `agents.md` 2b): the file a subagent's overwrite was judged on is the file the write opens, and a file swapped in while the call ran is refused or reported as an unknown outcome; an edit reads and writes one open file; the owner's undo records name their root and a link at the recorded path is refused; trash moves go through opened folders with a no-replace rename; result files are not written through a link; the record names the descriptor that wrote (device, inode, birth time where the file system gives one), a child's record ends with the child.
  Not verified: other architectures and file systems (`renameat2` and birth time tried on this machine only), the Disk page's removal end to end. Said, not built (the spec): a write already running when a call times out finishes unrecorded; a folder on the way renamed after it was opened is followed by the open folder; a hard link in the home folder to a file elsewhere is written like any file.
- [x] Held captures (`specs/memory.md` section 11, `extension.md`): a page kept with the browser extension's Remember waits as a held file like an imported instruction file, and no model, recall or tool sees it until the owner accepts it in Settings -> Memory; Accept sends the hash of everything a model would read (name, description, type, project, body), 400 without it and 409 when it changed; a capture key can only create; Forget deletes a waiting capture and it stops counting toward the 50 waiting; an accepted capture keeps its origin and reads as a quote of the page; a waiting capture's file is refused to the file tools and to agent tokens.
  Not verified: a real extension or page; the Memory page suite on the final tree; captures accepted before this change keep no origin and read as the owner's. Known limit (`extension.md` section 7): while 50 captures wait a capture key can tell that a name exists.
- [x] A link out of the home folder (`specs/tools.md`): the file tools refuse a path whose real place leaves the home folder; undo and health fixes do not follow a link at a recorded path (the owner's own `~/.config` or `~/.cache` as a link out of the home folder is skipped by the health fixes, and an old worker undo record without a root is refused when the task folder is outside the home). Not verified: a home folder that is itself a link, a hard link in home to a file elsewhere (the kernel's `protected_hardlinks` is relied on), a real journal.
- [x] Open flags from libc (`kagent_core::platform::open_flags`): the no-follow and other open flags are the platform's own values, not Linux x86_64 numbers written by hand, and a test fails for a new hand-written number. Not verified: an aarch64 machine.
- [x] The window host's end (`specs/shell.md`): a host gone before its address was read counts as an end, so the daemon opens a new one; the order of the recording loop in replay is the order the model made the calls. Not verified: a real window host (fakes only).
- [x] Page suites that read before the answer had arrived: four suites (time, health, training datasets, instruction import) failed under load because they read the page before its answer was there; they now wait for the condition. One real page bug came out of it: the instruction import showed its result before the list was refreshed (`web/src/settings/import/InstructionOffers.tsx`). `scripts/gate.sh --keep-going` now shows the output of every failed suite. Not verified: the suites on a loaded machine other than this one.
- [ ] The known gaps of the self test (`specs/self-test.md` section 3): no fence around `read_file` and `shell` output, no end marker
  on other wrapped text, programs not known as writers in Full control (#447).

## Free GPU and memory (`specs/resources.md`)

- [x] A model whose known window cannot take the request is not loaded: the walk goes on with a notice; a full window is no provider failure; the waiting line says when a summary is being made. `GET /api/resources`, `POST /api/resources/free` (owner only), the card in System, Overview and the button in Local models; a sleeping model KAgent used is unloaded by the daemon (section 3a).
  Not verified (fakes only): a real llama.cpp router, real nvidia-smi and `/proc` numbers, a real Ollama. The window of an unloaded router model is read from the router's model list (`--ctx-size`); not verified on the real router for unloaded models in KAgent (the facts file says `/models` lists the full args).
- [ ] With no fast model and a chat model whose window is too small for the turn, the title request still loads that model (#441).

## Plasma widget, the file split and the owner's checks (v0.0.3, open)

- [ ] The Plasma widget (`docs/PLASMA-NATIVE.md`): 1a, built: the compact icon with its state by colour (muted, screen-watch eye, alert badge), the waveform when the slot is wide, and the popup with Listen, Mute, Open KAgent and Stop everything (the daemon's refusal shown as plain text, "daemon not reachable" instead of a stale state, the link to the daemon in `DaemonClient.qml` with the token only in the `Authorization` header). 1b, built: the orb in the popup (`popupLook`, `orb` by default, `waveform` brings the old view back), a Canvas drawing with its rules in `orb.js` tested with node (`scripts/test-plasmoid-orb.mjs`, a gate suite).
  Open: 1c, the always-on-top floating widget, waits for the owner's check of 1a and 1b on a real panel. Not built: a volume slider, a permission picker, the last exchange (they need a route the widget can call with the owner token). Not verified: everything on a real panel: the QML parsing, the Canvas calls, colours, the size of the popup, CPU use, `PlasmaCore.Types.*Status`, `Kirigami.Theme` colour names, `xhr.timeout`, the `executable` data engine that reads the token file (no `qmllint` here). The owner's checklist: `qmllint plasmoid/org.kde.kagent.voice/contents/ui/*.qml`, `plasmoidviewer -a plasmoid/org.kde.kagent.voice`, then `kpackagetool6 -t Plasma/Applet -i plasmoid/org.kde.kagent.voice` (every flag unconfirmed: read `--help` first); Listen needs `voice.audio = daemon`. The Qt 6 QML tools are the owner's install.
- [x] A-split: files over about 400 lines, area by area, move only (AGENTS.md rule "Files over ~400 lines"). Before the split 88 files of `.rs`, `.tsx`, `.ts`, `.py` and `.sh` under `crates`, `web/src`, `scripts`, `window` and `extension` were over 400 lines; 68 were split in 11 areas, one commit per file.
  Built: 25 files are still over 400 lines (measured 2026-12-24), all on purpose. 22 are 401 to 410 lines, within "about 400" (among them `crates/kagent-core/src/tools/editor.rs` 406 and `crates/kagent-core/src/agent/mod.rs` 401, whose three central loop functions carry markers that must not move). Three are larger: `crates/kagentd/src/live/mod.rs` 547 (the voice session loop: moving the arms of its select loop needs a control-flow type, different borrows and a changed drop order, so it is a redesign, not a move), `scripts/picker_web_lib.py` 982 (suites replace 14 of its names at run time, so `Mock`, `Page`, `Env` and the replaceable functions must stay together) and `crates/kagentd/src/server.rs` 492 (the route table stays in one piece on purpose). The follow-ups are the open items below.
- [ ] Redesign of the voice session loop in `crates/kagentd/src/live/mod.rs` so it can be split (a state struct and one method per arm of the select loop).
- [ ] The page suites' shared library: suites replace its names at run time, which keeps `Mock` in one 426-line class; an explicit way to substitute routes would let `scripts/picker_web_lib.py` be split.
- [x] `scripts/test-shell-web.py` stops with a KeyError when `KAGENT_DIST` is not set; it should say what is missing.
- [x] `scripts/gate.sh --fast` follows imports two levels when picking suites (`scripts/gate_suites.py`, a library of a library), so a suite that reaches a library only through a longer chain is not selected when that library changes.
- [x] `scripts/take-screenshots.py` has no help option and starts for real when called with `--help`.
- [ ] The owner's real-world checks of v0.0.3 (everything above that says "Not verified" against a real service, machine or account; the lists are in `docs/milestones/v0.0.3.md` section 6): a real Home Assistant, the microphone and speakers (`voice-audio.md` section 9), a real GitHub repository for the push step and the readiness watch, the window and the widget on a real KWin and Wayland, the extension in his browsers, Jira, Telegram, Gemini, Deepgram, ElevenLabs, OpenRouter and OpenCode, the llama.cpp setup and migration checklists (`local-models.md` 13F.11, 13D.10), the models folder before the first Move, the first dataset download, a real coder run each, and the what's-new pictures by eye.
- [ ] Tests that fail now and then under load: `remote_door` "the window hears of the change", the pairing listener "address in use"
  in `remote_pairing`, `shutdown_kills_what_runs_and_waits_for_nothing` (#431), `a_file_that_vanishes_or_changes_is_left_out_with_a_note`
  (#449), and `coders::tests::notice::a_long_run_that_ends_sends_one_toast_and_one_notification_...` ("the failure toast" is
  missing; failed once in the whole gate on master 30f873ad9 on 2027-01-02 beside other builds, passed 5 of 5 alone).
- [ ] Found by the live walk of What's new and not fixed there: the compare entry promises a cost the table does not show, and an
  import refuses a whole file for one placeholder line (#380).

## Diagrams in an answer (`specs/diagrams.md`)

- [x] D1: the `diagram_show` tool, its checks, the store shared with widgets, the route, `sequence` and `waterfall` drawn in the page, the skill `diagram-design`.
  Built: also drawn when the answer forgot the marker. Tried with a local Qwen4 35B, 40 requests: 36 gave a valid diagram (sequence 18 of 20, waterfall 18 of 20). Not verified: the second skin, the native window, a phone, Telegram and voice end to end.
- [x] D2: `flow` with KAgent's own layered layout, zoom, path highlighting, export.
  Built: also Save as SVG and PNG for every type. Tried with a local Qwen4 35B, 20 requests: flow 10 of 10 valid at the first call, sequence 5 of 5, waterfall 4 of 5 (once the model wrote the data into its answer and did not call the tool). Not verified: the second skin, the native window, a phone, a real download in a real browser, a screen reader.
- [x] D3: a run's plan as a live graph, its workers as a waterfall.
  Built: Table or Graph in the Plan tab, Time in the Overview (from the attempts). Tested in headless Chrome against a mock run. Not verified: a real run, a light-theme run of the whole suite, the second skin, the native window, a phone, a screen reader.
- [ ] D4: `timeline`, where the time of a turn went, what changed.
- [x] D5: Mermaid fences read into these types.
  Built: `flowchart`/`graph` and `sequenceDiagram` with notes and blocks, whole or not at all, with Show code (`specs/diagrams.md` section 12); 11 of 12 hand-written realistic fences draw. Not verified: fences of a real model, the second skin, the native window, a phone, a screen reader, a real download in a real browser.
- [ ] A widget whose marker the answer forgot is not shown (seen once in the same 40 requests): give it what diagrams have.

## v0.0.4

Owner's decision of 2026-12-27, after a review of openclaw (github.com/openclaw/openclaw, MIT, TypeScript): these six are the next
milestone. Ideas only, no code is taken over; the paths name the page of that repository that describes the idea. Each gets its own spec
first. Not verified: only the head of each of those pages was read, no source code.

- [ ] Event triggers for tasks: a task starts on an event, not only by time (`specs/automations.md` has `remind`, `agent`, `workflow`,
  `self`, all by time). First an IMAP mailbox watch (IDLE, no open port) that starts an isolated reader session with a restricted tool set
  per allowed sender; the mail is untrusted data, never instructions (security work). Later: signed webhooks.
  (`docs/automation/imap.md`, `docs/automation/mcp-events.md`)
  Built (part, `specs/triggers.md` sections 2 and 7, #408): an event trigger starts an approved workflow (not a task of `specs/automations.md`)
  when another run ended or a pull request changed on GitHub (polled with the owner's `gh`). Not built: signed webhooks, and a task
  of `specs/automations.md` started by an event. Not verified: a real `gh` and a real repository.
  Mailbox watch, `specs/mail-watch.md`. Built (parts M1 to M4): the watch and its signed store, the read-only IMAP connection, the sender
  and proof checks, the claim, the decisions; the reader, its answer in a conversation of its own, the owner's routes, the
  password, Check, Read now; (M3) the reader's six tools with their limits. (M4) the page Settings -> Mailboxes with every field of the watch, links as text in a watch's conversation, Open and Delete under what a reading made. Not verified: any real
  mail server, a real model as the reader, the page against the real daemon. (#483 to #486, #498, #502, #505, #506, #508)
- [x] Session goal: one objective per conversation; after each turn another one starts until the goal is done or blocked, it survives a
  restart and runs under the spend caps and the rules of unattended work (`specs/spend.md`). (`specs/session-goal.md`)
  Built (part G1): the stored goal, the driver, the tool `goal_end`, the four routes, the restart; the window (part G2): `/goal` (with `--turns N`) and the
  goal above the composer with Pause, Resume (ten more turns at the limit) and Remove. Built in #487, #488 and #501
  (`crates/kagentd/src/goal/`, `web/src/components/GoalStrip.tsx`). Not verified: a real model, the window against the real daemon,
  a card of a subagent of a goal turn in the window.
- [ ] Masked secret request: a tool by which the agent asks for a secret, the owner types it into a masked card and the model gets only a
  reference, never the value; generalises the PDF password card (`specs/ocr.md` 12.10). References into the keyring, then KeePassXC
  (security work). (`specs/secret-request.md`)
  Built (parts S1 and S2): the tool `secret_request`, the card's event and routes, the keyring item, the list and delete; the tool
  `secret_run` (a command gets a secret as an environment variable, a card at every call) and the refusal of commands that read the
  keyring; the window's card and Settings -> Secrets (S3). Not built: KeePassXC (S4). Not verified: the real keyring, the
  window against the real daemon.
  Built in #489 to #491 and #500 (`crates/kagentd/src/secret_request/`).
- [x] Side question: a question about the running conversation answered next to the turn, without entering the history and without
  disturbing the turn. (`docs/tools/btw.md`)
  Built (`specs/side-question.md`; #446, #449, #450): `/btw` in the composer, the panel, the price first for a paid model, Stop, the
  routes. Not built: follow-up questions, a side question by voice or Telegram, one that may read files, keeping an answer. Not
  verified: how much of the prompt cache a real provider reads, a real model, a real local model with one slot.
- [x] Deep research: a tool or skill over the existing web search, fetch and reader that returns a report from several sources with
  citations, exact quotes and a list of what could not be verified, with limits on domains and spend. (`docs/tools/deep-research.md`)
  Built (`specs/research.md`; #453, #455, #460, #461): `/research` and the tool `research`, the card with depth and cost, the steps,
  the check of every quote by code, the report with "Not verified", Save. Not built: PDFs, pages behind a login, the owner's own
  files as sources, follow-up questions to a report. Not verified: any real model or page (`research_quotes_gated` has not been
  run, so how often a small local model copies a quote exactly is unknown), a real search engine, the default costs.
- [x] Backup command: one command that backs up every store of KAgent (config, data, memory, tickets, time files) with a check of the
  archive and retention; today only a backup per migration. (`docs/cli/backup.md`)
  Built (`specs/backup.md`, parts B1 to B3; #438, #442, #444, #445): `kagentd backup` with `--dry-run`, `--to`, `--with-keys`, `list`, `verify`, `restore --into`, the retention.
  Not built (B4, only if the owner wants it): a Settings page and a daily time; a backup is made only when the command is run.
  Not verified: KWallet, a large data folder, `gpg` 2.4 (`specs/backup.md` section 12).
- [ ] Left by the reviews of the v0.0.4 parts (each its own small fix):
  `TokenStore::set` deletes the keyring item and then puts the new one, so an error between the two loses a token (Telegram, Jira,
  Home Assistant); `secrets/all.rs` `keep` shows the one-step way.
  A backup cannot be made when a link's target holds `//` or `/./`: the archive library rewrites it and the list keeps the
  original (`backup/write.rs`; read in the library's source, not reproduced).
  `tickets list` and `tasks list` give the model a title that a mail, a captured page or a security check steered, without the
  outside mark the description has.
  The shell check counts every `env ...` and `awk ...` as read-only, and does not see the writes of an interpreter or of
  `install`, `rsync`, `curl -o`, `wget -O`, `tar -C`, `patch`, `touch`, `mkdir` into a protected folder: in Trusted and Full
  they run with no card (`specs/research.md` section 9).
  A session goal: one own message of the owner takes the conversation's mark of unattended work off while a background command
  or a media job of a goal turn still runs (`specs/session-goal.md` section 6.3); for the owner to decide.
- [ ] Kubernetes clusters (`specs/kubernetes.md`, security work): the owner lists clusters (k3s first), KAgent reads them through the owner's own kubectl.
  Built (KB1): `settings.kube`, the `kube` tool with its fixed table of reads, the redaction, the shell guard for raw cluster commands (class L), the
  kubeconfig files on the token guard's list. Not built: `diagnose`, changes with undo, the Settings page, the Clusters view, the reads for the
  live voice, cloud sign-in helpers (EKS, GKE, AKS). Not verified: any real cluster and any real kubectl (`specs/kubernetes.md` sections 14 and 15).
- [ ] Session goal: the owner confirms the defaults it was built with (restart behaviour, denied cards, the turn limit and others;
  `specs/session-goal.md` section 15; #488).
- [ ] Mailbox watch: a watch file that another program edited still takes a new password before its form is saved again (#498).
- [ ] The PDF password route `/document-password/{id}` passes for a paired phone; decide whether to close it (#490).

## v0.0.5

Owner's decision of 2026-12-17: these security items are not built in v0.0.3. Moved from v0.0.4 on 2026-12-27.

- [ ] N13 npm supply-chain scanner (own spec). N14 process guard (own spec).
- [ ] The router password in Secret Service instead of `<config>/router.secret` (G7).
- [ ] Persistence watch: process attribution of honeytoken hits through eBPF (needs a
  streaming op in the root helper; today a best-effort `/proc` fd scan).
- [ ] Decoy SSH keys, tripwires and a hardening check (plan `plans/compromise-hardening.md`, local); needs the owner's yes.
- [ ] Owner-only actions signed by a key held by the native window, outside the page's storage (Jira logging, approvals): today whoever holds
  the owner's API token can send them (`specs/token-guard.md` section 5, `specs/time-tracker.md` section 13).
- [ ] The shared sandbox's unshare fallback does not contain a hostile program (security work, found by the review of the training datasets, `plans/review-training-datasets.md` M1; stronger model): it maps the owner's uid to root, hides only the home and the temp folders and never makes `/` read-only, so files outside the home (a models folder on another disk) stay writable and `/run/user/<uid>` stays reachable, where `systemd-run --user` starts a process outside the sandbox. Needs `/` read-only, a tmpfs over `/run`, `/media` and `/mnt`, and a probe that proves `/run/user` is hidden. Until then the owner checks that Settings -> Training names `bwrap`, not `unshare`, before a Hub dataset is prepared.
