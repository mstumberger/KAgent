# KAgent user guide

What KAgent does and how to use it, by task. It is short on purpose: each part says what to click or say, what you will see, and
what is off until you turn it on. The screenshots come from a mocked window with invented data. What each feature does in detail is in
`docs/specs/`; what is new in this version is in [WHATS-NEW.md](WHATS-NEW.md), and KAgent answers "what is new" from it.

Words: the **Brain** is the model that thinks in a chat. A **ticket** is a wish with a project and a line saying what "done" means.
The **desk** plans a ready ticket with Claude Code, and nothing is built until you say go.

## 1. Open KAgent and choose a model

Start `kagentd` as the [README](../README.md) says and open the link it prints. On the left are your conversations, grouped by project,
and under them the views: Voice, Tasks, Tickets, Time, Runs, Alerts, Changes, Security, System and Settings.

![A conversation with a tool card and the work panel](images/chat.png)

1. Open Settings, then Models, and press Add provider. Pick a provider (Anthropic, OpenAI, Gemini, OpenRouter and others) and paste its
   key, or add Ollama for a model that runs on this machine.
2. Choose the model of the conversation with the model control of the message box.

![Settings, Models](images/settings-models.png)

No cloud key? Settings, Local models lists models that fit your graphics card, each with a Download button (they run in Ollama).

![Settings, Local models](images/settings-local-models.png)

## 2. Ask a question, approve a change, undo it

Type in the message box. When the answer needs a change on your machine, a card appears with what will change and why. **Allow once**
runs it, **Deny** refuses it. The card for a root action says so and asks every time.

- How much KAgent may do alone is the permission control of the message box: Read-only (every change is refused), Ask (a card for every
  change, the default), Trusted (ordinary changes run, typing, messages, reboot and root still ask) and Full control (everything runs
  except root actions). Use Ask unless you have a reason.
- Every change is written to the Changes view. Open Changes and press **Undo** on a row to take it back.

## 3. Talk to KAgent

The Voice view has one big **Talk** button. It starts a voice session; **Stop talking** ends it, **Mute mic** and a volume slider are
beside it.

![The Voice view](images/voice.png)

Voice is off until you choose a voice model. Open Settings, then Voice: pick a **Live model** (a Gemini live model, so add a Gemini
provider first) or choose the pipeline, where speech services you pick turn your speech to text and read the answer aloud. Under
Thinking you choose who thinks: the live model, the live model that hands the hard questions on, or the chat model.

![Settings, Voice](images/settings-voice.png)

Before KAgent changes anything by voice it says what it is about to do and waits for your spoken "yes" or "confirm". A root action is
confirmed on the card, not by voice. **Listen on start** (off by default) opens a voice session after you log in.

Also by voice: "look at my screen", "turn the volume down", "open the browser".

## 4. Ask for work by voice

Say what you want done: a fix, a feature, research. In voice KAgent does not start workers or plans itself. It passes your words on,
asks you what is missing (which project, how it will be known to be done), and makes a **ticket** in the Tickets view. A ticket that
lacks a project or a "done when" line is not ready, and KAgent says what is missing instead of guessing.

The same works by typing: say "add a ticket for ..." in a chat, or press New ticket in the Tickets view (the key `c` does too).

## 5. Look at the plan and say go

A ready ticket is planned by **Claude Code** in plan mode: it reads the project and writes the plan on the ticket. Open the ticket in
the Tickets view, and the plan stands under "Plan" with these buttons:

- **Go** starts the build, once you have read the plan. You can also say "go" in a voice session after KAgent has told you about the
  plan; only your own spoken word counts.
- **Ask for changes** sends your words back and the plan is made again.
- **Drop** stops the ticket.
- Under "Build" you choose who builds it: Claude Code alone, or the team (a planner, builders and a reviewer of another tool).

![A ticket with its plan and the Go button](images/tickets-plan.png)

What is needed and what is off:

- Claude Code must be installed and logged in, as in your terminal. KAgent never installs it. Settings, Coding agents lists the tools
  it found, with a **Check** button (and **Test**, which starts one short job and uses a little of your subscription).

  ![Settings, Coding agents](images/settings-coders.png)

- Planning at once is on by default, up to 10 plans a day. The card "Ticket plans" on the same page turns it off (the ticket then waits
  for its Plan button) and sets the daily number.

  ![The card Ticket plans](images/settings-ticket-plans.png)

- A ticket marked security is built by Claude Code alone and only on your click.

## 6. Give a job to Claude Code straight from a chat

Ask in the chat: "have Claude Code find out how the login works in the website project". KAgent starts a coding run in that project.
Research and plans first: it tells you the plan, and on your go the second step makes the change. The first run in a conversation asks
you; from voice it asks every time. The same Settings page, Coding agents, holds the profiles (what a run may do), the time limit and
the starts per minute.

## 7. See what runs

- **In the chat**: the work capsule above the message box opens the work panel with the agents, the plan and the progress of this
  conversation.

  ![A conversation with subagents in the work panel](images/agents.png)

- **Runs**: every run of a workflow with its tasks, and the workers and their progress. A run can be paused, continued or stopped, a
  worker can be told something or interrupted, and a run waits when it hits a usage limit and goes on after the reset.

  ![The Runs view](images/runs.png)

- **Tasks**: your scheduled tasks and background commands. **Alerts**: what the watchers found (kernel warnings, failed services, disk
  space, logins that fail, changes to autostart). **System**: the health check and the Disk page.

## 8. Read what changed, then merge it yourself

A finished task has a Changes tab in its run: a side-by-side view where you comment on lines (the comments go back to the worker) and
press **Approve** when a task waits for you. KAgent builds in branches and worktrees of its own. It never merges, rebases or deletes a
branch: merging and releasing stay yours.

## 9. What is new

Open Settings and pick **What's new** (it sits right after About, and About links to it). The newest version is at the top with the badge
"Installed". Each feature is a card with a short text, the steps to try it and, where there is one, a picture you can click to enlarge.
Under "Also in this version" stand the changes that have no card yet. The first time you start a newer version, a short notice says so and
has a button that opens the page; a fresh profile shows no notice.

You can also ask "what is new in KAgent?" or "kaj je novega?" in a chat or by voice. KAgent answers from the same list
([WHATS-NEW.md](WHATS-NEW.md)), names the version the list is for, and says "not in my list" for what it does not hold. A line that
ends with "not tried for real yet" was built and tested against stand-ins only. Settings, About links to this guide.

## 10. Other things you can switch on

Each is off, or needs a step from you, until you do it.

- **Telegram** (off): Settings, Telegram. Switch the bot on, paste the token of your bot (from BotFather), press **Show pairing code**, and send
  `/start <code>` to the bot from the chat that should talk to KAgent. Only that chat is served.
- **Google Calendar** (needs your sign-in): Settings, Calendar. It also sends a morning report.

  ![Settings, Calendar](images/settings-calendar.png)

- **Time tracker** (off): Settings, Time tracker, switch it on. It follows the focused window with idle and pause and shows a day and a
  month in the Time view. **Markets** (off): Settings, Markets.
- **Screen watch**: ask "tell me when the build finishes" and a local vision model watches the screen.
- **Projects and memory**: add a project in Settings, Projects. Its conversations, tickets and memory then follow it in the side menu.
- **The small widget**: the same window in a compact layout, always on top.

  ![The widget](images/widget.png)

- **Notices** appear as toasts: an error stays until you close it, a recovery fades after a few seconds.

  ![Notices as toasts](images/toasts.png)

## When something goes wrong

- A voice session says "Voice error": open Settings, Voice, and check that a live model is chosen and its provider has a key.
- A model is out of quota: a notice says so and KAgent answers with the fallback model when you set one (Settings, Models).
- KAgent never runs `sudo` for you. When root setup is needed it prints the commands for you to run (`kagentd sudoers` in the README).
