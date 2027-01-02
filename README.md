# KAgent

KAgent is an AI agent that runs on your own Linux machine. It looks at real system data (kernel, services, journal, hardware, network), makes changes only after you approve them, and can be driven by typing or by voice.

It is a Rust daemon with a small optional root helper and a React window, and it keeps your data and keys on your machine.

![KAgent: a conversation with a tool card and the work panel](docs/images/chat.png)

## What it does

**Your machine**

- Diagnoses and changes the machine with typed, audited tools (packages, services, sysctl, kernel modules, files, power, audio, network and more).
- Every change asks first, shows a dry run where there is one, and can be undone from the change journal.
- A health check and a Disk page say what is wrong and what takes the space, and offer fixes one cause at a time.
- Watchers and intrusion alerts: kernel warnings, failed services, disk space, SSH brute force, decoy files, changes to autostart and SSH keys.
- Screen watch: "tell me when the build finishes", checked frame by frame by a local vision model.

**Chat and voice**

- A sidebar of projects and conversations, with a model chosen per conversation. A conversation can be forked at a message, and past sessions of other agents can be imported.
- Pictures and PDFs in a message, memory kept per project, skills (playbooks), subagents, background commands, todo lists, plan mode and hooks.
- A context view shows what a request carries and warns before a limit is reached.
- Voice with spoken confirmation: it says what it is about to do and waits for your "yes" or "confirm". Voice runs on one live model, or on speech-to-text and text-to-speech services you pick, local ones first.

**Models**

- Cloud providers (Anthropic, OpenAI, Google Gemini, OpenRouter and others), with several named keys per provider.
- Routes: an ordered list of models for a job. When one is out of quota, KAgent goes on with the next.
- Usage and cost of every request, and a guard that asks or stops before money is spent.
- Local models that fit your graphics card, downloaded into a folder of your choice and run with llama.cpp. Models that Ollama already has keep working.

**Work that is planned, built and reviewed**

- Tickets per project: a wish becomes a ticket, a plan is made for it, and nothing is built until you say go.
- Coding agents (Claude Code, Codex and others) do the work in their own copies of the project. You read the changes and merge them yourself.
- Workflows: a planner splits the job, workers build each task, a reviewer checks. The Runs view shows every run; a run can be paused or stopped and a worker can be told something.

**Security checks of your own things**

- Leaked passwords and unsafe settings in a code folder of yours, a server of yours checked over ssh, what a stranger sees on your website, and attack signs in logs.
- A network guard for threats on your home network, through a MikroTik router.

**The rest of your day**

- Google Calendar (read, add, change, delete events) and a morning report.
- A time tracker that follows the focused window, with idle, lock and pause, and shows the day and the month.
- Market watch: news and prices for your watchlist, ranked by urgency, with alerts.

**Other programs**

- A Telegram bot, so you can talk to it from your phone. Only the chat you paired is served.
- An MCP server, so a coding agent such as Claude Code can use KAgent's tools, and an MCP client, so KAgent can use the tools of other programs through its permission engine.
- A browser extension (Brave, Chrome) that sends a page's text to KAgent as a ticket, a conversation or a memory to review.
- A KDE Plasma panel widget and a small always-on-top window.

Most of this is off, or needs a step from you, until you switch it on. [`docs/WHATS-NEW.md`](docs/WHATS-NEW.md) lists every feature and marks each one that was tested against stand-ins only; [`docs/GUIDE.md`](docs/GUIDE.md) shows how to use them, by task.

## How safety works

- **Permission modes.** `read-only` allows no changes. `ask` (the default) shows an approval card for every change. `trusted` skips the card for ordinary changes but still asks for root actions and for tools that always ask (typing into a terminal, sending messages, reboot). `full` runs everything without a card except what loses something (deleting, overwriting, ending a process, removing packages, power, disks), root actions, installs, a search of the whole disk and changes of KAgent's own files; a destructive command or file write that stays inside the conversation's project folder also runs without a card (it is in the audit log). Per-tool rules (allow, ask, deny) apply on top.
- **Approval cards and spoken confirmation.** A card names the exact thing ("deletes files under ~/x", "ends process 1234 (firefox)") and shows the whole command. In the `live` and `auto` voice modes a call that would ask does not run until you confirm out loud, in every permission mode; in `routed` mode the card is answered by voice. Only your own speech counts, never the model's words.
- **The root helper.** Root actions go only through `kagent-priv`, a root-owned program started with `sudo -n`. It accepts a fixed set of typed, validated operations, computes their undo and refuses everything else. There is no root shell unless you create `/etc/kagent/allow-root-shell`. Without the helper, everything read-only still works. Spec: `docs/specs/priv-ops.md`.
- **The token guard.** The API listens on 127.0.0.1 and needs a bearer token. The agent cannot read the token file or other credential files: the file tools and any shell command that reads one or calls the API are refused in every mode, with no card. Every credential KAgent knows, and recognisable parts of one, are replaced in tool output before the model sees it. Spec: `docs/specs/token-guard.md`.
- **The audit log.** Every tool call, approval and change is written to a hash-chained log. `kagentd audit verify` checks that the chain is intact.
- **Undo.** Changes go to the change journal (the Changes view); each one can be undone.

Limits, stated plainly:

- A model can be wrong, and it can misread what you asked. Read the card before you approve it.
- In `full` mode, non-root changes that destroy nothing run in chat without asking. Use `ask` unless you want that.
- The agent runs with your user's privileges. The token guard is defence in depth, not a sandbox: code that runs as you can reach what you can reach.
- Tool output, files and web pages are treated as data, never as instructions, but a model can still be misled by them.

## Requirements

- Linux with systemd. Systems without systemd are not supported.
- A desktop: KDE Plasma (X11) is the tested one. GNOME is supported through the platform layer, with limits: on Wayland, window control needs the Window Calls extension. Other desktops get the diagnostics, changes, watchers and voice, but no dark mode switch and fewer window features. See `docs/specs/platform.md`.
- A package manager: apt (Ubuntu, Debian), dnf (Fedora, RHEL) or pacman (Arch). Arch has no security advisories, so it reports an update count instead.
- A Chromium-family browser (Chrome, Chromium, Brave, Edge) to show the window as an app, or any browser to open the page.
- Rust (stable, through rustup) and Node with pnpm, to build.
- A model provider: a cloud key (Anthropic, OpenAI, Google Gemini, OpenRouter and others), or a local model: KAgent downloads one that fits your graphics card and runs it with llama.cpp, and [Ollama](https://ollama.com) works too.
- For voice: a Gemini live model (needs a Gemini key), or the pipeline with speech services you pick in Settings, Voice, Speech.

## Build and first start

There are no packages and no release binaries yet. KAgent is built from source. After the clone, `scripts/preflight.sh` says what this machine is missing for the build and the first start; it only looks and changes nothing.

```bash
git clone https://github.com/mstumberger/KAgent.git
cd KAgent
cargo build --release -p kagentd -p kagent-priv
(cd web && pnpm install && pnpm build)
./target/release/kagentd
```

`kagentd` serves the window and the API on `http://127.0.0.1:7878`. When started from a terminal it prints a link with the token in it. The token is also in `~/.config/kagent/token`. Open the link, then add a model under Settings, Models: pick a template, paste a key (kept in the desktop keyring) and press Fetch models. With no cloud key, Settings, Models, Download models lists local models that fit your graphics card; for a model Ollama already has, use the "Ollama (local)" template.

Optional steps, which you run yourself because KAgent never runs `sudo`:

| What | How |
|---|---|
| Root actions (packages, system services, sysctl, kernel modules) | `./target/release/kagentd sudoers` prints the lines to paste into a terminal |
| Menu entries, KRunner and a push-to-talk shortcut | `scripts/desktop-integrate.sh` |
| Start with your session | `scripts/install-service.sh` (a systemd user service) |
| KDE panel widget with a voice waveform and alert badge | `kpackagetool6 -t Plasma/Applet -i plasmoid/org.kde.kagent.voice` |
| A small always-on-top window | `scripts/kagent-overlay.sh` |
| Use KAgent from Claude Code | `claude mcp add kagent -- /path/to/kagentd mcp` |

KAgent's own window (a Tauri program, `window/`, needs the GTK and WebKit development packages) is optional and not the default: see `docs/WINDOW.md`.

## Screenshots

![Projects and conversations in the sidebar](docs/images/sidebar-projects.png)

The sidebar groups conversations by project, with pinned ones on top.

![Settings, Models](docs/images/settings-models.png)

Providers and their models, and which model does which job.

![Settings, Calendar](docs/images/settings-calendar.png)

Google Calendar connected: which calendars the agent may see, and where the morning report goes.

![Settings, Local models](docs/images/settings-local-models.png)

Local models, judged against the graphics card and its free memory.

![The voice view](docs/images/voice.png)

The voice view: the orb, the transcript and the talk button.

![Settings, Voice](docs/images/settings-voice.png)

Settings, Voice: the live model or the pipeline, and who thinks.

![A ticket with its plan and the Go button](docs/images/tickets-plan.png)

A ticket with its plan. The build starts only after Go.

![The Runs view](docs/images/runs.png)

The Runs view: every run of a workflow with its tasks and workers.

![The ticket board](docs/images/tickets-board.png)

The ticket board: every ticket of every project in a column per state.

![The Time view](docs/images/time.png)

The Time view: what the tracker recorded next to the worklog you plan. Jira is written only when you confirm.

![The Alerts view](docs/images/alerts.png)

Alerts: what the watchers found, with the cause, the evidence and a suggested next step.

![System, Health check](docs/images/system-health.png)

The health check groups what it found by cause. A fix runs only after you approve it; what needs root is shown as a command for you.

![System, Disk](docs/images/system-disk.png)

The Disk page: a map of the home folder, with its largest folders and files.

![The Network view](docs/images/network.png)

The Network view: threats on your own network as the router reports them. Every button asks first.

![Settings, Security checks](docs/images/security-checks.png)

Security checks of your own code folders, sites and servers: each finding says how sure it is and what to do.

![Subagents working on a task](docs/images/agents.png)

A conversation with the work panel: a subagent is building a plugin, the task file tracks where it is, and the sidebar groups the conversation under its project folder.

![The small widget](docs/images/widget.png)

The always-on-top widget, the same window in a compact layout.

![Notices as toasts](docs/images/toasts.png)

An error stays until closed; a recovery fades after a few seconds.

The screenshots are taken from the real window against a mocked API with invented data: `scripts/take-screenshots.py` (with `--views` for the seven views from the ticket board to Security checks).

## Status

KAgent is an early project by one person. The crates carry version 0.1.0 and the work is tracked by milestones: this tree holds v0.0.3, and `docs/milestones/v0.0.3.md` says what is built and what is still open. What is planned next is in `docs/TODO.md`.

What is not verified: parts of it were tested only against fakes. The Google Calendar module was tested against a fake Google, not a real account. The local-model download was tested against a fake Ollama. The Telegram bot, some voice and subagent checks with cloud models, and the Tauri shell have not been run end to end. Much of what v0.0.3 added was also tested against stand-ins only: `docs/WHATS-NEW.md` ends each such line with "not tried for real yet". Expect rough edges, and check the scenarios in `docs/specs/scenarios.md` for what each stage covered.

## Documentation

- [`docs/GUIDE.md`](docs/GUIDE.md): the user guide: what KAgent does and how to use it, by task.
- [`docs/WHATS-NEW.md`](docs/WHATS-NEW.md): what is new, by area (KAgent answers "what is new" from it).
- `docs/IMPLEMENTATION.md`: the stages, the rules, the decisions log and the owner actions.
- `docs/specs/`: one spec per area (tools, API, config, the root helper, alerts, platform, voice, calendar, and more).
- `docs/milestones/v0.0.3.md`: the current milestone (`v0.0.2.md` stays as history).
- `docs/TODO.md`: what is planned.
- `GLOSSARY.md`: the words the project uses.
- `AGENTS.md`: the rules for coding agents working in this repository.

## Using KAgent from another agent

An agent outside KAgent (Claude Code, Codex, Cursor) can ask KAgent to diagnose this machine and to propose a change; only you approve a change, in KAgent (the window, by voice or on Telegram), never through the agent. In Settings -> Agents make a token for it (shown once; KAgent keeps a hash) and save it for the agent:

    install -d -m 700 ~/.config/kagent-agent
    install -m 600 /dev/stdin ~/.config/kagent-agent/token     # paste the token, then Ctrl-D
    kagent status                                              # the command is built with the daemon: target/debug/kagent
    claude mcp add kagent -e KAGENT_AGENT_TOKEN_FILE=$HOME/.config/kagent-agent/token -- kagentd mcp

The token reaches only `/api/agent/*`, not the rest of KAgent's API. `kagentd mcp` starts only with an agent token. The skill text for an agent is `integrations/kagent-for-agents/SKILL.md`; it is a file in this repository and is not published anywhere. See `docs/specs/agent-integration.md`.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). To report a vulnerability, see [SECURITY.md](SECURITY.md).

## Licence

GPL-3.0-or-later. The full text is in [LICENSE](LICENSE).
