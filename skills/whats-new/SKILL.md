---
name: whats-new
description: what is new in KAgent v0.0.3 and what it can do now (kaj je novega, kaj zmore). Answer such questions from this list, never from a web search. Areas: voice, chat and conversations, models and providers, tickets and the desk, workflows and coding agents, window and look, settings and safety, the machine, network, time, calendar and markets, other programs
---
This is the whole list of what is new in KAgent v0.0.3. Answer from it only: say that you speak of KAgent v0.0.3, pick the lines that fit the question, and give them in the owner's language, short. Something that is not in the list is "not in my list". A line that ends with "not tried for real yet" is said with that. Do not search the web for this and do not add from memory.

# What is new in KAgent

This list is for KAgent v0.0.3: what was added since the last version on the main line, area by area, newest first.
A line that ends with "not tried for real yet" was built and tested against stand-ins only, not on your own machine or accounts.

## Voice

You can talk to KAgent, by one live model or by speech services you pick, and it asks out loud before it changes anything.

- You can talk to KAgent live: it greets you when you start listening, speaks in a voice you can change, takes a volume setting, and can look at your screen when you ask.
- A second way to talk, pipeline voice: your speech is turned into text, the Brain answers, and a voice reads the answer aloud, and you can cut in while it speaks (not tried for real yet).
- You pick the speech services in Settings -> Voice, free and local ones first, and every one has a Test button.
- Before an action that changes the machine KAgent asks you out loud, and only your own spoken yes counts: noise, a note from KAgent itself or the model's own words never do (not tried for real yet).
- When a plan or a result is ready KAgent tells you at a pause, the talk goes on from that ticket, and you can say go for the plan it told you about (not tried for real yet).
- By voice KAgent only hands a job off: it asks what is missing and makes the ticket, and it cannot start workers or plans itself (not tried for real yet).
- Listening can start with KAgent itself, and the microphone is sent at the right speed whatever the device runs at (not tried for real yet).
- A root update you confirmed by voice now really runs, where before it was confirmed again and again and never ran (not tried for real yet).

## Chat and conversations

Chat now remembers more and wastes less: memory in folders, projects, forks, pictures and imported sessions.

- KAgent knows what is new in itself: ask "what is new" or "kaj je novega" in a chat or by voice and it answers from a list that ships with it, names the version and says "not in my list" for what it does not hold (not tried for real yet).
- There is a user guide, by task, for someone who does not program, with screenshots, linked from Settings -> About.
- A chat is never silent: waiting says so, a turn without an answer says why, and a long conversation stays fast to scroll.
- You can attach a PDF or paste, drop and attach pictures to a message, and KAgent sends them to a model that can read them or describes them once.
- When a ticket still lacks something, KAgent asks for it on a card in the chat (not tried for real yet).
- Pictures sent to the Telegram chat are read too.
- Projects have their own page in Settings, appear in the side menu with their conversations, tickets and memory, and can be hidden.
- Memory lives in folders by type, shown as a tree on the Memory page with what needs a review on top, is handed to the agent and to live voice as a map, and keeps its project's rules.
- Fork from here and Edit on any message start a new conversation from that point, kept under the original (not tried for real yet).
- KAgent keeps the conversation tidy for the model: big tool results go to a file, a repeated read is not run again, the start of every request stays the same, and a context view shows what a request carries and warns before a limit is reached.
- The agent works from a short set of core tools and finds the others by search, and a long job keeps its state in a task file.
- A reply that only says thanks is not taken as a request, a failure is explained, and a success is checked before it is claimed.
- Web search is careful: it spaces its searches and walks through a chain of search engines.
- Updates of the system can be run from chat with the list of what would change shown first.
- A code graph per project answers who calls what, once you have said yes to indexing it.
- Skills the agent writes in a project follow that project's rules.
- A conversation can be tried again after a failed turn, and an export says its date, session and model.
- Past sessions of Claude Code and ZCode can be imported as conversations, from the page or the command line, and an MCP server can be added by its address.
- Files that a model made are kept and shown in the chat.
- Conversations can be renamed, moved, archived and deleted, with undo, and several can be selected at once.

## Models and providers

Many more models and providers, ordered by route, with limits, cost and local models you download.

- Local models without Ollama: the Local models page lists models that run in llama.cpp, such as Qwen4 for two 12 GB cards, with the settings they were measured with; Install downloads every part from the Hub, checks each one, reuses a part that is already on disk, and Remove unloads the model first (not tried for real yet).
- A ring, a card and a page show what you have used of each provider, with limits, cost of every request and reports you can export.
- A guard asks or stops before money is spent, with a price per model and an estimate before a call.
- Several providers and several named keys per provider are supported, including OpenRouter and OpenCode with their own model lists, prompt caching for Anthropic, and any model that speaks a known interface.
- A route is an ordered list of models for a job: KAgent moves on when one is out of quota, keeps a reserve for you, and gives up on a provider that does not start answering.
- Models of every kind (text, pictures, audio, speech) are listed with what each takes and makes.
- Two models can be compared on the same job side by side.
- Images, audio and transcription are made by models you choose, with a price estimate and a budget per day and month, and recipes that run through the same budget.
- A skill can be taught to a small local model: samples from a stronger model within a budget, a safe place to run code, and a test on held-out examples before it is offered (a new Settings tab) (not tried for real yet).
- Text is read from pictures on this machine, page by page with tables, installed from the Local models page after you accept the licence.
- Local models can be searched, downloaded with resume and a check, started on demand, registered with Ollama and kept in a folder of your choice, with a recommendation of what fits this machine.
- Every model and effort is chosen in one place: providers first, with search and filters, per conversation and in the widget.

## Tickets and the desk

A wish becomes a ticket, a plan is made for it, and the build starts only on your go.

- On weekends KAgent plans its own accepted tickets, builds them only on your word in a separate copy of the project, and checks the safety files twice (not tried for real yet).
- KAgent reviews its own sessions with Claude Code, shows what it found, and you accept, drop or join each finding (not tried for real yet).
- When work ends you get one message from the recorded facts, as a toast and on the ticket, and a ticket can be built by a team of coding agents that review each other (not tried for real yet).
- Tickets per project (list, board and a detail pane) hold your wishes: a ticket has a kind and a project, is ready only when it says what done means, and keeps your own answers word for word (not tried for real yet).
- A ready ticket is planned by Claude Code, you see the plan on the ticket and say go, ask for changes or drop it, and only your go starts the build (not tried for real yet).
- Work that is linked is marked when a ticket changes, and tickets of another project follow that project's rule.
- A scorecard per role and model shows from finished runs who is good at what.

## Workflows and coding agents

Claude Code, Codex and others do the work in their own copies of the project, planned, built and reviewed in rounds.

- A workflow is a plan, work and review in rounds: a planner splits the job, workers build each task in a separate copy of the project, a reviewer checks, and a run that hits a usage limit waits and goes on after the reset (not tried for real yet).
- Every worker request is counted against its run and task, a budget stops a task and asks you, and a task that makes no progress is parked.
- The engine runs the checks you approved in a protected place and gives the results to the reviewer as facts, and a report lists which branches do not merge cleanly.
- You can tell a running worker something, interrupt it, or see what it is doing, and its work is compared side by side.
- A schedule can start a workflow run, and definitions can be duplicated, edited and deleted in Settings -> Workflows.
- The Work panel shows the agents, the plan and the progress of the open conversation.
- Claude Code, Codex, OpenCode and Antigravity can do the work as coding agents, with profiles you define, and you read what changed in a side-by-side view and comment on lines that go back to the worker (not tried for real yet).

## Window and look

KAgent has its own window and a new look.

- What's new in the app: a page in Settings lists what changed in each version, with steps to try every feature, and a short notice tells you when a new version is installed (not tried for real yet).
- KAgent has its own window: no frame, with its own bar, one place for the widget and for the main window, a switch between them without a flash, and a tray icon (not tried for real yet).
- The window is closed when it is hidden and opened again where it was, so it costs nothing while you do not use it.
- The side menu lists conversations and projects, can select several at once, and the side menu and the right panes are resized by their edge.
- Every page fits from a phone width to a wide screen, a warning cannot push controls out of reach, and a hidden page stops its timers.
- A newer build is noticed at the next load and told to the open window.
- The page stays fast: only what is near the screen is drawn in a long conversation, and budgets that fail the build keep it so.
- Notices appear as toasts in a stack instead of one line in the header.
- The System Interface look is the default, with its own mark, fonts and colours, and the theme can follow the system.

## Settings and safety

One Settings place for everything, and tighter rules for what runs on your machine.

- Settings takes over the side menu with a Back button, every page fits any width, and a page that crashes does not break the others.
- Settings has pages for Voice, Speech, Models and routes, Local models, Workflows, Tickets, Telegram, MCP servers, Training, extensions and the start of KAgent, and the agent can change a setting for you when you ask.
- The shell tool refuses a root command with hidden characters, asks for every command that runs sudo, and has an allow list you edit in Settings -> Tools; the page has a router with back and forward.
- A call from an outside agent always asks you, one decision says what a turn may receive of a project, checks run in a protected place that sees only the folders you granted, and every save goes through a temporary file so a crash cannot leave half a file.

## The machine

KAgent keeps an eye on health and disk and costs little while idle.

- A weekly health check runs by itself, groups what it finds by cause, shows the history and its trend, and offers cleanup that needs no root, listing the rest as commands for you to run.
- The Disk page shows file systems and a usage map of your home folder, with a cleanup you tick item by item: caches, containers, models, old large files, and virtual machines listed only.
- Screen watch looks at the screen for a goal you set and tells you when it happens, asks first on battery, and can find the box of a label for a click.
- Answers you gave with Always in the past are carried over to the allow list, or shown as not carried over.
- The System page shows the power state, the stores and a Sweep now button.
- KAgent costs little while idle: its work is counted and checked against budgets, stores are capped and swept, local models are let go after idle, and on battery the background work slows down.
- KAgent knows your graphics card and how much memory it has.

## Network

A guard for threats on your home network, through your router.

- The network guard watches the router for threats on your network, never blocks the devices you listed as safe, has a kill switch (off by default), checks the router's certificate and treats the router's text as untrusted (tried only against a pretend router, not tried for real yet).

## Time, calendar and markets

Your time, your calendar and the markets you follow.

- The morning report lists runs that ended or wait and cards nobody answered.
- Market watch reads news and prices for your watchlist, ranks what is urgent, tests your rules on history and alerts you, and keeps your holdings with amounts you can hide.
- The time tracker follows the focused window with idle, lock and pause, knows work hours and folders, asks what you were working on when you switch, and shows the day and the month, with evidence from git, the shell, editors, the browser and calls, and a Jira card.
- Google Calendar can be read and changed by KAgent, with undo, places looked up on the web, and your calendar in the morning report.

## Other programs

Telegram, a browser extension and other programs' tools.

- Telegram is a remote that only you can use: a command menu, a live message per run with buttons, voice notes in and out, and a file's content only when you ask for it.
- KAgent can use other programs' tools as an MCP client: local ones or by address, with a sign-in, and every tool goes through the permission engine; other agents can use KAgent the same way with a limited token (tried against pretend servers only, not tried for real yet).
- A browser extension for Brave and Chrome sends a page's text as a ticket, a conversation or a memory to review, after pairing (not tried for real yet).
- A browser of KAgent's own reads web pages, with a guard on where it may go, and you pass a human check once.
- KAgent can go back in your own tab, asking you first.
