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

- The orb in the Plasma widget: the popup of the KAgent panel widget shows the voice orb: a glass sphere that follows who speaks and how loud, with the last moments of voice around it. The widget settings switch back to the waveform (not tried for real yet).
- A KDE panel widget with Listen and Mute: the KAgent panel widget for Plasma 6 shows the state as the colour of its microphone icon, the open alerts as a badge and the waveform when it has room. Its popup has Listen, Mute, Open KAgent and Stop everything, and says so plainly when KAgent is not running (not tried for real yet).
- A spoken yes before a change: before KAgent changes something during a voice session it says what it is about to do and waits. Only your own spoken yes counts: noise, a note of KAgent itself or the model's own words never do. This is about sound, so it has no picture (not tried for real yet).
- Speech services you pick: pipeline voice turns your speech into text, lets the Brain answer and reads the answer aloud, with the speech services you pick in Settings -> Voice -> Speech, local and free ones first. A key is stored once and never shown again, and Test shows what was heard (not tried for real yet).
- Talk to KAgent: press Talk in the Voice view and speak: KAgent greets you, answers aloud in a voice you can change, writes the conversation on the right, and turns the volume or looks at your screen when you ask.
- Ask for work by voice: say what you want done and KAgent hands it off as a ticket: it asks which project and how you will know it is done, makes the ticket, and tells you at a pause when the plan is ready, so you can say go. It never starts workers by voice (not tried for real yet).
- Listening can start with KAgent itself, and the microphone is sent at the right speed whatever the device runs at (not tried for real yet).
- A root update you confirmed by voice now really runs, where before it was confirmed again and again and never ran (not tried for real yet).

## Chat and conversations

Chat now remembers more and wastes less: memory in folders, projects, forks, pictures and imported sessions.

- Pictures and PDFs in a message: paste, drop or attach pictures and PDFs to a message. KAgent sends them to a model that can read them, or has them described once, and a PDF is shown on your message as a card with its pages and the text that was read.
- See exactly what is in the context: every part in the card behind the context ring opens into its items: rules, memory files, tool groups, the largest messages and results, with their sizes. It also shows the free room and what was not sent, and a message row takes you to that message. The card only shows, it removes nothing (not tried for real yet).
- Leave things out of a conversation: in the card behind the context ring you can leave a tool group, server, tool, skill or recalled memory out of this one conversation, and put it back. It asks first, as the next request is sent without the cache. A tool or skill left out is refused too; a memory is only no longer added on its own (not tried for real yet).
- See what a request carries: the ring in the message box fills as the conversation grows. A click opens a card with what each request carries (the system prompt, the tools, the messages), the tokens and the cost so far, and Compact conversation, before a limit is reached.
- Deep research: for a question one page cannot answer: KAgent searches, reads several pages and writes a report. It checks by code that every quote stands on its page and lists what it could not verify. It cannot tell whether a page is right. Pages, time and cost have limits (not tried for real yet).
- Edit a diagram, and KAgent makes the changes: change a boxes and arrows diagram in an answer by drawing: move, wire, rename, add or remove. Press Done, confirm the list of changes, and KAgent works out what to change where the drawing came from, asking as it always does (not tried for real yet).
- Diagrams inside an answer: KAgent can draw how something flows and where the time went: who calls whom as a sequence, or a waterfall of what took how long. Each one says whether it was measured on your machine, read from a document or only illustrates an idea (not tried for real yet).
- Boxes and arrows in a diagram: KAgent can also draw how parts connect, a process or states as boxes and arrows. You can zoom, click a box to light up what leads to it and what follows, and save the drawing as a picture (not tried for real yet).
- Mermaid diagrams are drawn: when an answer holds a Mermaid flowchart or sequence diagram, KAgent now draws it instead of showing its code. If it holds something KAgent cannot draw in full, you see the code as before (not tried for real yet).
- Fork a conversation, edit a message: fork from here starts a new conversation from any message, with a link back, and keeps it under the original in the side menu. Edit puts a message you sent back in the box: send it changed and the talk goes on from there, the old one is kept (not tried for real yet).
- Import sessions of other agents: settings -> Import finds your past sessions of Claude Code, ZCode and Copilot CLI on this computer, lets you choose folders and a period, shows a preview, and brings them in as conversations of their projects. Their tool calls are shown as text and never run again.
- Memory as a tree: settings -> Memory shows what KAgent remembers as a tree of folders by type and project, with what the agent wrote by itself under Needs review on top. Open a memory to read it, follow its links, edit it, forget it or delete it.
- Projects: add your project folders in Settings -> Projects. Each project has a name, a default coding agent and a note, shows how many conversations and tickets it has, keeps its own memory, and can be hidden; the side menu groups conversations by project.
- Spreadsheets and presentations read as text: KAgent reads spreadsheets (xlsx, ods) and presentations (pptx, odp) as text, sheet by sheet and slide by slide. Hidden sheets, rows, columns, slides and shapes, notes and comments get a label; invisible characters are shown. Formulas are never run, links and macros never followed (not tried for real yet).
- The agent can ask you for a password without ever seeing it: when work needs a password or a token, the agent asks on a card in the conversation. What you type goes into this machine's keyring; the agent gets a name only. A command gets the value only when you allow that command on its own card, and can then send it anywhere (not tried for real yet).
- Give a conversation a goal and KAgent keeps working on it: type /goal and what you want done. After each turn KAgent starts the next one by itself until it says the goal is done or blocked, or it reaches its limit of turns (10 unless changed). It runs under your spend limits and cannot answer approval cards for you (not tried for real yet).
- Ask a side question while the work goes on: type /btw and a question to ask something about the open conversation, also while KAgent works. The answer shows in a panel above the box and never enters the conversation, so the work goes on as if you had not asked. It answers from what the conversation holds and runs nothing (not tried for real yet).
- KAgent knows what is new in itself: ask "what is new" or "kaj je novega" in a chat or by voice and it answers from a list that ships with it, names the version and says "not in my list" for what it does not hold (not tried for real yet).
- There is a user guide, by task, for someone who does not program, with screenshots, linked from Settings -> About.
- A chat is never silent: waiting says so, a turn without an answer says why, and a long conversation stays fast to scroll.
- When a ticket still lacks something, KAgent asks for it on a card in the chat (not tried for real yet).
- KAgent keeps the conversation tidy for the model: big tool results go to a file, a repeated read is not run again, the start of every request stays the same, and a context view shows what a request carries and warns before a limit is reached.
- The agent works from a short set of core tools and finds the others by search, and a long job keeps its state in a task file.
- A reply that only says thanks is not taken as a request, a failure is explained, and a success is checked before it is claimed.
- Web search is careful: it spaces its searches and walks through a chain of search engines.
- System updates can be started from a chat, and the packages that would change are listed before anything runs.
- A code graph per project answers who calls what, once you have said yes to indexing it.
- Skills the agent writes in a project follow that project's rules.
- A conversation can be tried again after a failed turn, and an export says its date, session and model.
- Imported sessions can also come from the command line, and an MCP server found in another agent's settings can be added by its address.
- Conversations can be renamed, moved, archived and deleted, with undo, and several can be selected at once.

## Models and providers

Many more models and providers, ordered by route, with limits, cost and local models you download.

- Compare models on one job: compare in the Runs view gives the same task to two to four workers, each in its own copy of the project with the same limit. The facts stand side by side, the reviewer is not told who made which, and Show which model reveals it when you want.
- Decision models label market headlines: KAgent knows a decision model of llama.cpp, which answers pick-one and yes or no questions and never chats. Pick one in the Models settings and it labels the headlines of market watch first. When it is not set or fails, the chat model labels them as before (not tried for real yet).
- Your own model tags: local models get tags by themselves, such as thinking, vision or their size. You can add your own and hide the ones you do not want by dragging them (not tried for real yet).
- Free GPU and memory: see what KAgent and the local model servers hold of GPU memory, RAM and swap, and free the idle models at a click. A sleeping model KAgent used is unloaded by itself, since it still holds swap. A model too small for the conversation is skipped and the reason is shown (not tried for real yet).
- Screen watch, markets and training in llama.cpp: a model that runs in KAgent's own llama.cpp router now watches the screen (with its image projector), reads market headlines and tests a model you trained; a frame still goes to a local model only, idle models sleep by themselves, and the Disk page lists model files one by one (not tried for real yet).
- Move your Ollama models to llama.cpp: models Ollama already downloaded now run in KAgent's llama.cpp router without a new download. Apply asks first and moves a setting only after the router loaded the model. Undo puts back what it changed and says what it left. Ollama's folder is never changed (not tried for real yet).
- Local models without Ollama: the Local models page lists models that run in llama.cpp, such as Qwen4 for two 12 GB cards, with the settings they were measured with; Install downloads every part from the Hub, checks each one, reuses a part that is already on disk, and Remove unloads the model first (not tried for real yet).
- Your own llama.cpp service is seen: a llama.cpp server you run yourself, for example as a service, is shown as running with its address, also when its program is not on PATH. One click adds it as a provider; a stopped service says how to start it. KAgent never stops it and sends it nothing before your click (not tried for real yet).
- KAgent sets up llama.cpp for you: one click fetches the official llama.cpp build for your computer and proves it runs. Ahead of the click it says what it downloads and what a server of your own already holds on the GPUs; that server is left alone. Update, roll back or remove later; each says a running local chat ends (not tried for real yet).
- A local model in llama.cpp keeps its footing: KAgent reads the real window of a llama.cpp server on this machine, compacts early, sends the model's thinking back where the server wants it, offers the reasoning levels the model takes, and says plainly when an answer is cut (not tried for real yet).
- The first answer after a start knows the server's window: when KAgent starts, it reads the window of a llama.cpp server on this machine, so the first turn is sized by it. A local model is told the time once per turn, so the server keeps its prompt cache (not tried for real yet).
- Local models and reading text: settings -> Local models shows what fits this machine's graphics card and downloads models with a check. The same page installs the reading of text from pictures on this machine: Tesseract with Slovenian data, or OCRia once you have read its licence.
- Pictures and speech made by models: ask for a picture or for speech in a chat. KAgent asks first, naming the provider, the model and a price estimate, then shows the result with Save, Save as recipe and Send to Telegram, within a budget per day and month that you set.
- One model chooser everywhere: every place where you pick a model uses the same chooser: providers first, then their models, with search across all of them and filters. It is in the message box, the default models, the agent profiles and the widget.
- Tags of a llama.cpp model as badges: KAgent reads the tags a llama.cpp router lists for a model and shows them as badges, so you see at a glance which models are for red teaming. red-team and uncensored stand out in the warning colour. A tag is only shown and searched: it changes nothing about what the model may do (not tried for real yet).
- Usage of one model, from its row: a model's row in Settings keeps Test and has a menu with Edit, Usage and Delete. Usage shows that model's requests, tokens, what was spent, a chart per day and the price now. The Usage page's chart can show the cost too (not tried for real yet).
- One folder for all models: every model lives in one folder you choose, for example on another disk; nothing loads or downloads elsewhere. A missing disk is said and waited for. Old models move in by your click and are not offered as a second download. New models skip Ollama's store. The Disk page lists files stored twice (not tried for real yet).
- Slovenian text: the better of two readings: slovenian text in a picture is read twice and KAgent keeps the better reading. A PDF read from its text layer is no longer marked as possibly wrong in č, š and ž; only scanned pages are (not tried for real yet).
- Control the llama.cpp router: the llama.cpp page can start, stop and restart the router, and take every model out of memory with one button. It also holds how long an unused model stays loaded (not tried for real yet).
- Routes: models in an order: a route is a list of models for one job, in your order. When one is out of quota or fails, KAgent goes on with the next, and each entry can use a named key of its provider. You pick a route in the model chooser like a model.
- Strata on this computer: KAgent can use Strata, a separate program that runs large models on a small GPU. Its page shows whether it runs, and starts, stops and restarts its saved services, frees their memory, and adds a model file you already have (not tried for real yet).
- Teach a local model a skill: settings -> Training has a stronger model write tasks within a budget, keeps only the samples that compile and pass in a safe place, trains a small local model, and offers it only when it beats its base on tasks it never saw (not tried for real yet).
- Training data from Hugging Face: settings -> Training can look at a dataset on the Hugging Face Hub before it takes anything: its licence as the card states it, the files with their sizes and the first rows. Only your click on Download takes it. Every file is checked, and Remove deletes what KAgent wrote (not tried for real yet).
- Usage and cost: settings -> Usage shows your requests by day and by who made them (chat, voice, workers, tasks), the tokens, the cost as the providers report it and the limits now, and exports the table.
- A ring, a card and a page show what you have used of each provider, with limits, cost of every request and reports you can export.
- A guard asks or stops before money is spent, with a price per model and an estimate before a call.
- Several providers and several named keys per provider are supported, including OpenRouter and OpenCode with their own model lists, prompt caching for Anthropic, and any model that speaks a known interface.
- A route is an ordered list of models for a job: KAgent moves on when one is out of quota, keeps a reserve for you, and gives up on a provider that does not start answering.
- Models of every kind (text, pictures, audio, speech) are listed with what each takes and makes.
- Local models can be searched, downloaded with resume and a check, started on demand, registered with Ollama and kept in a folder of your choice, with a recommendation of what fits this machine.

## Tickets and the desk

A wish becomes a ticket, a plan is made for it, and the build starts only on your go.

- Pick the model for plans and builds: a plan now recommends which Claude model should build it, you see that before you say go, and the ticket shows the model that was really used. You can also fix the models yourself (not tried for real yet).
- The self queue: switched on in Settings -> Coding agents -> Ticket plans, the self queue plans KAgent's own accepted tickets on the day and hour you choose, within the caps you set, and builds one only on your word, in a separate copy of the project (not tried for real yet).
- KAgent reviews its own sessions: review in the Tickets view sends today's finished sessions where something went wrong to Claude Code, and lists each finding with the quotes it is based on and a proposed ticket. You accept, drop or join each one (not tried for real yet).
- The window shows why a ticket does not start: each card and ticket shows what the desk does with it: queued, planning, plan ready, building, or held and why. A ticket with no kind says so and gets one with a click. You switch starting on per project, pause the queue, press Start or Stop on a ticket, and move an Inbox ticket into a project (not tried for real yet).
- Move a ticket to todo and it is planned: in a project where you switch it on, your own move of a ready ticket to todo starts its plan by itself, one ticket at a time. Only the plan: the build still waits for your Go. It is off by default, and a move by a model, a phone or a web page starts nothing (not tried for real yet).
- Plan a ticket, then say go: a ready ticket is planned by Claude Code. The plan stands on the ticket with Go, Ask for changes and Drop, and only your go starts the build, which the ticket then follows (not tried for real yet).
- A ticket tells when its worker goes off track: while a run builds a ticket, Went off marks a worker that went silent, repeats a call or an error, wrote files outside its task's files, reached its limit, or ignored your note. KAgent's own record decides, never the worker's words. For a coder only silence and the limit are known (not tried for real yet).
- When work ends you get one message from the recorded facts, as a toast and on the ticket, and a ticket can be built by a team of coding agents that review each other (not tried for real yet).
- Tickets per project (list, board and a detail pane) hold your wishes: a ticket has a kind and a project, is ready only when it says what done means, and keeps your own answers word for word (not tried for real yet).
- Work that is linked is marked when a ticket changes, and tickets of another project follow that project's rule.
- A scorecard per role and model shows from finished runs who is good at what.

## Workflows and coding agents

Claude Code, Codex and others do the work in their own copies of the project, planned, built and reviewed in rounds.

- Backtest: past runs can be collected in a set and replayed from the same commit and plan with another model; the page shows the recorded facts of both side by side. A set can be deleted (not tried for real yet).
- Choose a workflow for a conversation and start it there: next to Plan there is a Workflow button. While a workflow is chosen, your next message is the goal of a run of it instead of a chat message, and the conversation shows the run with its progress, Open run and Stop. Typing /run, the workflow and the goal does it once (not tried for real yet).
- Coding agents and the changes: claude Code, Codex, OpenCode and Antigravity can do the work as coding agents, with profiles you define. What changed is shown side by side or unified, file by file, and can be opened in your editor or taken back (not tried for real yet).
- A run drawn: its plan as a graph, its time as bars: in Runs you can see a run's plan as boxes and arrows that change while the run works, and in its Overview how long each task and each try took (not tried for real yet).
- Flows: draw a flow: a flow, a graph of steps, can now be drawn in Flows: add boxes, fill each one's form and wire one outcome to the next step. Check and Save show what KAgent finds on the box it is about, and Run starts the flow (not tried for real yet).
- Flows that start by themselves: a flow, a chain of steps in a file of yours, can start on a schedule, on a trigger, or when you ask in a conversation. With nobody there it never answers for you: a step that needs your yes waits. Steps can also call a tool, use a skill, repeat for a list, or post in a conversation (not tried for real yet).
- Flows: edit your workflows by drawing: in Flows you can now move the boxes, draw and delete wires and add steps, and it changes what KAgent does. On the Map a wire from one workflow to another starts the second when the first ends; schedules and GitHub triggers are drawn the same way (not tried for real yet).
- Flows: your workflows as pictures: a new Flows entry in the menu draws a map of your workflows, schedules and triggers, and a picture of every workflow in its own tab. Settings still has the full form of a workflow (not tried for real yet).
- Hand a coding task to another coding agent: KAgent can hand unfinished work from Claude Code to Codex, or back, or pick it up again in a new run. It reads where the first coder stopped, writes a short note (what is done with evidence, what is open, the branch, what to leave alone) and starts the other coder with it. Nothing is pushed (not tried for real yet).
- Is the pull request ready?: KAgent can watch a pull request a run pushed, with your own GitHub login, read only. It tells you once when it is ready to merge or blocked by failing checks, a conflict or open review threads. A draft or checks still running show on the run's page, without a notice. It never merges (not tried for real yet).
- Protected paths of a run: a workflow can name files no worker may change, such as the test script; a change to one stops the round before any check runs (not tried for real yet).
- A task says when its branch was pushed: on a run's page the ladder of a task reaches pushed when KAgent's own record shows you approved the push and it finished for the task's commit. A failed or denied push, or a push of another commit, leaves the task where it was, and the words say why (not tried for real yet).
- Export of a run: a run can be exported as one archive with a list of every file, each attempt and each prompt; what looks like a secret is removed (not tried for real yet).
- Runs, and a word to a worker: runs shows every workflow run with its tasks and workers. In a conversation the Work panel lists the agents: open one to see what it is doing, its files and its todo list, and tell it something or interrupt it while it works (not tried for real yet).
- Event triggers: a workflow can start when another run ends or when a pull request changes on GitHub (never one from a fork); the same event never starts two runs (not tried for real yet).
- A workflow is a plan, work and review in rounds: a planner splits the job, workers build each task in a separate copy of the project, a reviewer checks, and a run that hits a usage limit waits and goes on after the reset (not tried for real yet).
- Every worker request is counted against its run and task, a budget stops a task and asks you, and a task that makes no progress is parked.
- The engine runs the checks you approved in a protected place and gives the results to the reviewer as facts, and a report lists which branches do not merge cleanly.
- A schedule can start a workflow run, and definitions can be duplicated, edited and deleted in Settings -> Workflows.

## Window and look

KAgent has its own window and a new look.

- What's new in the app: a page in Settings lists what changed in each version, with steps to try every feature, and a short notice tells you when a new version is installed (not tried for real yet).
- KAgent's own window on Wayland: KAgent's own window was checked on Wayland in a nested KWin: it hides and shows again with the page, its state and the microphone kept. There the widget is an ordinary window, not kept above the others (not tried for real yet).
- Its own window, the widget and toasts: KAgent has its own window without a frame, a tray icon and a compact widget in the same place. Notices come as toasts: an error stays until you close it, a recovery fades. The picture shows the toasts; the frame and the tray are not in it (not tried for real yet).
- The window is closed when it is hidden and opened again where it was, so it costs nothing while you do not use it.
- The side menu lists conversations and projects, can select several at once, and the side menu and the right panes are resized by their edge.
- Every page fits from a phone width to a wide screen, a warning cannot push controls out of reach, and a hidden page stops its timers.
- A newer build is noticed at the next load and told to the open window.
- The page stays fast: only what is near the screen is drawn in a long conversation, and budgets that fail the build keep it so.
- Notices appear as toasts in a stack instead of one line in the header.
- The System Interface look is the default, with its own mark, fonts and colours, and the theme can follow the system.

## Settings and safety

One Settings place for everything, and tighter rules for what runs on your machine.

- Answer shape for a subagent: a subagent profile can declare the fields its answer must have. KAgent checks the answer by code, asks once more when it does not follow, and shows the fields on the card. A workflow worker is not held to it (not tried for real yet).
- Acknowledge alerts by asking: say "ack all alerts", or name some of them, and KAgent acknowledges them. A card lists them. High severity and anything that could be an intruder's work asks you every time. An acknowledged one opens again if something new happens. The Alerts view has a button for all alerts shown (not tried for real yet).
- Allowed commands and root: allowed commands in Settings -> Tools and permissions run without a card: one program with fixed arguments. Root, shells and interpreters are never allowed there, a root command with hidden characters is refused, and every command with sudo asks you.
- Approval cards that say what they are about: a card names the exact thing (which files go, which process ends) and shows the whole command. Text that only mentions rm raises no card. A command that reads KAgent's own keys or calls its own API is refused in every mode, and you are not asked (not tried for real yet).
- Attack signs from your server's logs: KAgent can watch the login log and the nginx access log of a server you proved yours and raise an alert for password guessing, probing and the like. It is off until you switch a server on. It only alerts: nothing is blocked and no log line is kept (not tried for real yet).
- Back up KAgent into one file: kagentd backup saves your conversations, memory, tasks and settings into one file, checks it, and removes old ones by a fixed rule. It is restored into a new folder, never over your data. Keys go in only if you ask, and then the file is encrypted. The agent cannot read a backup (not tried for real yet).
- Captured pages wait for your review like imported files: a page kept with the browser extension's Remember waits in Settings -> Memory like an imported file: no model is given it, even by name, until you accept it. If its text changed after you opened it, Accept says so. At most 50 captured pages wait at once (not tried for real yet).
- Find leaked passwords and unsafe settings in your code: three new checks for a code folder of yours: keys and passwords written in its files, those still in its history, and unsafe files and settings. A found value is never shown or stored: you get the file, the line and what to change (not tried for real yet).
- Decoy paths that catch somebody looking around your server: for a server whose logs KAgent watches, you can make four addresses that nothing links to and no honest visitor asks for. A request for one is a high alert at once. KAgent shows you the lines to add to the site yourself. It changes nothing on the server and blocks nobody (not tried for real yet).
- Deep audit: a model reads your code for weak spots: a model on this computer can read a code folder of yours and say where it looks weak. A second reading tries to prove each point wrong, and only the rest is shown. Lines that look like a secret are left out first. A cloud model reads the code only if you allow it for that folder (not tried for real yet).
- Import instruction files of other agents: settings -> Import finds the instruction files that Claude Code, Codex and Copilot keep for your projects and for you, shows their first lines, and keeps each one you choose as a memory that waits for your review. Nothing in them is followed, and no model is given one until you accept it (not tried for real yet).
- Passwords in imported notes are hidden: when you import another agent's instruction file, a password or token written in a sentence is hidden before you accept it, and a placeholder like your-token-here no longer gets the file refused (not tried for real yet).
- KAgent can read new mail of senders you trust: name a mailbox and the senders you trust. When your own mail server says such a sender is proven, a model reads the message and tells you what it says. KAgent only reads the mailbox. A message can make it do only what you ticked for that sender. The text goes to the model's provider (not tried for real yet).
- Remote access fills in this machine's address: settings -> Remote access now fills in the address of this machine when you choose your home network or your VPN, and offers the other addresses it found. You only press Save. Nothing is stored before that (not tried for real yet).
- Revoke a paired phone from this machine: settings -> Remote access -> Paired devices now has a Revoke button on every paired phone. After you confirm, its sessions end at once, the work it started is stopped, and it has to be paired again (not tried for real yet).
- Security checks from your phone: a paired phone can now use the security checks. It can look and stop a run at once. Every other action, and everything secret, asks for your fingerprint or face each time. The audit log names the phone. New on the page: a self test that tries the checks on built examples (not tried for real yet).
- Security checks of your own things: KAgent can check a code folder of yours for key and secrets files that are tracked in git, and tells you what to do. A website can be added and proven yours. It is off until you switch it on (not tried for real yet).
- Act on a security finding: retest, ticket, download, guide: a finding of the security checks can be looked at again, turned into a ticket in a project you pick, or downloaded with its report as Markdown, JSON, CSV or zip. A hardening guide says in plain words what else to do and what each check covers (not tried for real yet).
- A misspelt guard is said, and holds: a spelling mistake in a settings file written by hand no longer switches a guard off in silence: the stricter reading holds, and a notice names the file, the entry and the likely spelling. Full control shows a card for writes to KAgent's own files, and no change runs without a record (not tried for real yet).
- Check a server of yours over ssh: six new checks for a server you prove is yours: open ports, ssh settings, waiting updates, services and firewall, secret files and disk, and how far back logs reach. KAgent connects with your own ssh settings, only reads and never uses sudo (not tried for real yet).
- Settings with sub-pages and search: settings are sorted into six groups with sub-pages and a search field. Models is split into pages: providers, routes and local models, with llama.cpp, Ollama, Download models and Text from images on their own. Rare actions of a model sit in its "..." menu (not tried for real yet).
- Attack signs on this computer: KAgent can watch the programs and local ports of this computer and alert when a program trusts a certificate that could read its traffic, or when the defaults of a known attack tool are there. Off until you switch it on. It only alerts, and an alert is a lead, not proof (not tried for real yet).
- Check what a stranger sees on your website: three new checks for a website you have proven yours: its certificate, its security headers and cookies, and files that must not be public. KAgent only reads what any visitor could ask for, slowly and in small number. No page content is kept (not tried for real yet).
- A subagent that replaces existing files says so: when a subagent writes a whole file over one it did not make, its report names that file just under its first line, and the change can be undone. If no copy of the old file can be kept, such as a picture, it needs a yes on a card first. Shell commands and coding agents are not covered (not tried for real yet).
- Settings takes over the side menu with a Back button, every page fits any width, and a page that crashes does not break the others.
- Settings has pages for Voice, Speech, Models and routes, Local models, Workflows, Tickets, Telegram, MCP servers, Training, extensions and the start of KAgent, and the agent can change a setting for you when you ask.
- The shell tool refuses a root command with hidden characters, asks for every command that runs sudo, and has an allow list you edit in Settings -> Tools; the page has a router with back and forward.
- A call from an outside agent always asks you, one decision says what a turn may receive of a project, checks run in a protected place that sees only the folders you granted, and every save goes through a temporary file so a crash cannot leave half a file.

## The machine

KAgent keeps an eye on health and disk and costs little while idle.

- Health check and the Disk page: system -> Health check groups what it finds by cause, fixes what needs no root and lists the rest as commands for you. The Disk tab shows the file systems and, after a scan of your home folder, a map of what takes the room, with a cleanup you tick.
- Kubernetes clusters, read only: KAgent can look into the Kubernetes clusters you list: what runs, what is unhealthy, events, logs and rollouts. It changes nothing, and passwords, settings values and secrets stay hidden. Off until you add a cluster (not tried for real yet).
- A check of what is missing before the build: after the clone, the preflight script says what this machine lacks for the build and the first start: systemd, Rust new enough, a C compiler, node and pnpm, and notes about the browser, the keyring, the package manager, voice and the desktop. It only looks: nothing is installed or changed.
- Schedule policies: a scheduled task can catch up a missed time (up to 24 hours late), wait for the last run to end, and keep a pause between runs. Every time that did not run is listed with its reason. Set it on Tasks or on a workflow's Schedule card. KAgent can set it too, and always asks you first (not tried for real yet).
- Screen watch looks at the screen for a goal you set and tells you when it happens, asks first on battery, and can find the box of a label for a click.
- The System page shows the power state, the stores and a Sweep now button.
- KAgent costs little while idle: its work is counted and checked against budgets, stores are capped and swept, local models are let go after idle, and on battery the background work slows down.
- KAgent knows your graphics card and how much memory it has.

## Network

A guard for threats on your home network, through your router.

- Network guard: the Network view shows your router's state, the devices on your network, the threats found and the blocks in force. Blocking is off until you allow it, never touches the devices you listed as safe, and every block ends by itself. Tried against a pretend router only (not tried for real yet).

## Time, calendar and markets

Your time, your calendar and the markets you follow.

- Time, calendar and markets: the Time view shows your day as the time tracker recorded it, with evidence from other tools, next to the worklog you plan and what Jira already has, and the month. Google Calendar and market watch have their own pages in Settings.
- The morning report lists runs that ended or wait and cards nobody answered.
- Market watch reads news and prices for your watchlist, ranks what is urgent, tests your rules on history and alerts you, and keeps your holdings with amounts you can hide.
- The time tracker follows the focused window with idle, lock and pause, knows work hours and folders, asks what you were working on when you switch, and shows the day and the month, with evidence from git, the shell, editors, the browser and calls, and a Jira card.
- Google Calendar can be read and changed by KAgent, with undo, places looked up on the web, and your calendar in the morning report.

## Other programs

Telegram, a browser extension and other programs' tools.

- Telegram, MCP servers and the extension: MCP servers give the agent tools of other programs that you switch on one by one and that ask like any tool. Telegram is a remote only you can use that also reads the pictures you send, and the browser extension sends a page's text after pairing; those two are not in the picture (not tried for real yet).
- Telegram line for a waiting card: telegram can tell you, once, that a card has waited too long: who raised it as a kind, how long, and its short id. It never says what the card is about, has no buttons and is off by default (not tried for real yet).
- Telegram is a remote that only you can use: a command menu, a live message per run with buttons, voice notes in and out, and a file's content only when you ask for it.
- KAgent can use other programs' tools as an MCP client: local ones or by address, with a sign-in, and every tool goes through the permission engine; other agents can use KAgent the same way with a limited token (tried against pretend servers only, not tried for real yet).
- A browser of KAgent's own reads web pages, with a guard on where it may go, and you pass a human check once.
- KAgent can go back one page in a tab of yours, and it asks you before it does.
