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

The model control opens the model chooser: providers first, then their models, with a search across all of them. The same chooser is used
wherever a model is picked.

![The model chooser with a search](../web/public/whats-new/model-chooser-1.png)

A **route** is a list of models for one job, in your order: Settings, Models, Routes. When one is out of quota KAgent goes on with the
next, and an entry can use a named key of its provider. Pick the route in the chooser like a model.

![A route of four models, the first one out of quota](../web/public/whats-new/routes-1.png)

No cloud key? Settings, Models, Download models lists models that fit your graphics card: install them from the Hub into your models folder (KAgent runs them with llama.cpp). KAgent no longer downloads into Ollama's own store, which is outside the models folder; models Ollama already has keep working.

![Settings, Local models](images/settings-local-models.png)

## 2. Ask a question, approve a change, undo it

Type in the message box. When the answer needs a change on your machine, a card appears with what will change and why. **Allow once**
runs it, **Deny** refuses it. The card for a root action says so and asks every time.

- How much KAgent may do alone is the permission control of the message box: Read-only (every change is refused), Ask (a card for every
  change, the default), Trusted (ordinary changes run, typing, messages, reboot and root still ask) and Full control (everything runs
  except root actions). Use Ask unless you have a reason.
- Every change is written to the Changes view. Open Changes and press **Undo** on a row to take it back.
- **Diff** on a row of Changes shows what changed in a file, side by side or unified.

  ![A change of a file side by side in the Changes view](../web/public/whats-new/coders-diff-1.png)

## 3. Talk to KAgent

The Voice view has one big **Talk** button. It starts a voice session; **Stop talking** ends it, **Mute mic** and a volume slider are
beside it.

![The Voice view](images/voice.png)

You speak, KAgent answers aloud, and the conversation is written on the right.

![A spoken conversation in the Voice view](../web/public/whats-new/voice-talk-1.png)

Voice is off until you choose a voice model. Open Settings, then Voice: pick a **Live model** (a Gemini live model, so add a Gemini
provider first) or choose the pipeline, where speech services you pick turn your speech to text and read the answer aloud. Under
Voice, then Thinking, you choose who thinks: the live model, the live model that hands the hard questions on, or the chat model.

![Settings, Voice](images/settings-voice.png)

For the pipeline, open Voice, then Speech: pick a provider under Speech to text and one under Text to speech (local and free ones are listed first), save a key where
one is needed, and press **Test**: it records 3 seconds and shows the words it heard.

![The Test of speech to text shows what it heard](../web/public/whats-new/voice-speech-services-1.png)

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

After **Go** the ticket says Building and links the plan run and the build run.

![The ticket after Go, building](../web/public/whats-new/ticket-plan-go-2.png)

What is needed and what is off:

- Claude Code must be installed and logged in, as in your terminal. KAgent never installs it. Settings, Coding agents lists the tools
  it found, with a **Check** button (and **Test**, which starts one short job and uses a little of your subscription).

  ![Settings, Coding agents](images/settings-coders.png)

- Planning at once is on by default, up to 10 plans a day. The card "Ticket plans" in Settings, Coding agents, Ticket plans turns it off (the ticket then waits
  for its Plan button) and sets the daily number.

  ![The card Ticket plans](images/settings-ticket-plans.png)

- A ticket marked security is built by Claude Code alone and only on your click.

## 6. Give a job to Claude Code straight from a chat

Ask in the chat: "have Claude Code find out how the login works in the website project". KAgent starts a coding run in that project.
Research and plans first: it tells you the plan, and on your go the second step makes the change. The first run in a conversation asks
you; from voice it asks every time. Settings, Coding agents holds the profiles (what a run may do); its page Limits and worktrees holds the
time limit and the starts per minute.

## 7. See what runs

- **In the chat**: the work capsule above the message box opens the work panel with the agents, the plan and the progress of this
  conversation.

  ![A conversation with subagents in the work panel](images/agents.png)

- **Runs**: every run of a workflow with its tasks, and the workers and their progress. A run can be paused, continued or stopped, a
  worker can be told something or interrupted, and a run waits when it hits a usage limit and goes on after the reset.

  ![The Runs view](images/runs.png)

- **Tell a worker something**: open the work panel, click a worker, type in the box under its transcript and press **Send**; **Interrupt**
  stops what it is doing.

  ![A worker told to leave the old tests alone](../web/public/whats-new/runs-steering-2.png)

- **Compare**: in Runs, Compare gives one task to two to four workers with the same limit and shows the facts side by side; the reviewer is
  not told who made which.

  ![Three candidates side by side](../web/public/whats-new/compare-1.png)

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

![Settings, What's new](../web/public/whats-new/whats-new-1.png)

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

## 11. More of what is new, step by step

Each of these is a card on Settings, What's new, with the same steps.

- **Pictures and PDFs in a message**: paste a screenshot into the message box or drop it on the chat, add a PDF with the document button,
  and ask. The PDF shows on your message as a card with its pages.

  ![A message with a picture and a PDF](../web/public/whats-new/chat-pictures-pdf-1.png)

- **A goal for a conversation**: type `/goal` and what you want done, for example `/goal get the tests green`. KAgent starts the next
  turn by itself until it says the goal is done or blocked, or its limit of turns is reached (10; `/goal --turns 20 ...` for another, at
  most 50). The strip above the message box shows the goal with **Pause**, **Resume** and **Remove**. Nobody is asked during a goal
  turn: whatever would raise an approval card in Ask mode is refused there, in every permission mode, also in full control. KAgent is
  told why and goes another way or ends the goal as blocked. Allow the tool for the conversation first, or do that step yourself.
- **A side question**: type `/btw` and a question about the open conversation, also while KAgent works. The answer shows in a panel above
  the box and never enters the conversation.
- **Deep research**: type `/research` and a question. Check the depth and the most it may cost, press **Start**, then **Open the report**.
  Every quote was checked by code against its page; what could not be verified is listed.
- **A password the agent never sees**: when work needs a secret, a card asks for it. What you type goes into this machine's keyring and
  the agent gets a name only. Settings, Secrets lists the names.
- **Mail of senders you trust**: Settings, Mailboxes, **Watch a mailbox**. KAgent only reads; a model tells you what a proven message of
  a sender you named says, in a conversation named Mail.
- **A backup in one file**: in a terminal run `kagentd backup --dry-run`, then `kagentd backup`. It is restored into a new folder with
  `kagentd backup restore FILE --into FOLDER`.
- **Fork a conversation**: point at a message and press **Fork from here**, keep or change the name, press **Fork**. **Edit** on your own
  message puts it back in the box; send it changed and the talk goes on from there.

  ![The name dialog of a fork](../web/public/whats-new/fork-edit-1.png)

- **Projects**: Settings, Projects. Press **Add** next to a folder that was found; pick a project to set its name, coding agent and note.

  ![Settings, Projects](../web/public/whats-new/projects-1.png)

- **Memory**: Settings, Memory shows a tree by type and project, with **Needs review** on top. Pick a memory to read, edit or forget it.

  ![The memory tree with one memory open](../web/public/whats-new/memory-tree-1.png)

- **What a request carries**: click the ring in the message box. The card shows the system prompt, the tools and the messages, the tokens and
  the cost, and **Compact conversation**.

  ![The context card](../web/public/whats-new/context-view-1.png)

- **What exactly is in it**: in the same card press a part with an arrow to open its items, and an item to open what is inside. A message row
  takes you to that message, and **Not sent now** lists what was left out of the request.

  ![The context card with a part open](../web/public/whats-new/context-detail-1.png)

- **Leave things out**: in the same card point at a tool, a skill or a recalled memory, press **Leave out** and confirm. It holds for this
  conversation only; **Put back** is under **Not sent now**.

  ![The context card with Leave out on a tool](../web/public/whats-new/context-leave-out-1.png)

- **Import**: Settings, Import finds your sessions of Claude Code, ZCode and Copilot CLI. Press **Continue**, choose folders and a period,
  press **Preview**, then **Import**.

  ![Settings, Import, what was found](../web/public/whats-new/import-sessions-1.png)

- **Usage**: Settings, Usage. Pick a range; the bars show who made the requests, and the table can be exported.

  ![Settings, Usage for 7 days](../web/public/whats-new/usage-spend-1.png)

- **Reading text from pictures**: Settings, Models, Text from images. Tick that you read the licence and press **Install**.

  ![Reading text on this machine](../web/public/whats-new/local-models-ocr-1.png)

- **Pictures made by a model**: choose a model that makes images in Settings, Models, then ask in a chat. A card names the model and the
  estimate before anything is made; the result has **Save**, **Save as recipe** and **Send to Telegram**.

  ![Two pictures made in a chat](../web/public/whats-new/media-1.png)

- **Training**: Settings, Training, **New run**: a teacher, a budget and a student. When it is done, read the before and after table and
  press **Use this model** if you want it.

  ![A finished training run](../web/public/whats-new/training-1.png)

- **Training data from Hugging Face**: Settings, Training, **Datasets from Hugging Face**: type the dataset, press **Look at it**, read the licence,
  the sizes and the first rows, choose the files, tick that you have read the licence and press **Download**.

  ![A dataset looked at before the download](../web/public/whats-new/training-datasets-1.png)

- **Session review**: Tickets, **Review**, **Review today's sessions**. Accept a finding to make a ticket, drop it, or join it to another.

  ![Findings of the session review](../web/public/whats-new/session-review-1.png)

- **Self queue** (off): Settings, Coding agents, Ticket plans, the card Self queue. Switch it on, choose the day and the hour, and set the caps.

  ![The Self queue card](../web/public/whats-new/self-queue-1.png)

- **Toasts**: notices come in the corner; an error stays until you close it, a recovery fades.

  ![Two notices as toasts](../web/public/whats-new/window-widget-toasts-1.png)

- **Allowed commands**: Settings, Tools and permissions, Permissions, **Add a command**: one program with fixed arguments that then runs without a card.
  Root, shells and interpreters are never allowed there.

  ![Allowed commands](../web/public/whats-new/allow-list-root-1.png)

- **Health check and Disk**: System, Health check, **Scan**; the Disk tab, **Scan the home folder**, then click a box of the map.

  ![The health check, grouped by cause](../web/public/whats-new/health-disk-1.png)

  ![The map of the home folder](../web/public/whats-new/health-disk-2.png)

- **Network guard**: Settings, Network for the router's address and a read-only user, then the Network view. Blocking stays off until you
  allow it. It was tried against a pretend router only.

  ![The Network view](../web/public/whats-new/network-guard-1.png)

- **Time**: switch the tracker on in Settings, Time tracker, then open the Time view: the recorded blocks of the day next to the worklog you
  plan.

  ![The day in the Time view](../web/public/whats-new/time-calendar-markets-1.png)

- **MCP servers**: Settings, MCP servers, **Add a server**, then switch on its tools one by one and mark the ones that only read.

  ![A server with its tools](../web/public/whats-new/telegram-mcp-extension-1.png)

- **Local models without Ollama**: Settings, Models, Download models, the list Recommended. Each row says what the model needs and whether it
  fits this machine; **Install** downloads and checks every part, **Remove** frees the disk.

  ![The models for llama.cpp](../web/public/whats-new/llama-models-1.png)

- **Set up llama.cpp**: the card Set up llama.cpp says before any click what it downloads, where it goes and what another server already holds
  on the graphics card. Press **Set up llama.cpp** and confirm.

  ![The plan of the setup](../web/public/whats-new/llama-setup-1.png)

- **Move Ollama's models**: the card Move Ollama's models to llama.cpp. **Preview** shows what would happen to each model and each setting;
  nothing changes before **Apply**, and **Undo** puts it back.

  ![The preview of the move](../web/public/whats-new/llama-migrate-1.png)

- **Instruction files of other agents**: Settings, Import, **Look for instruction files**. Read each file's first lines, tick the ones you
  want and press **Import chosen**. Nothing in them is followed, and each one waits in Settings, Memory until you accept it.

  ![The instruction files found](../web/public/whats-new/import-instructions-1.png)

- **A captured page waits for your review**: a page kept with the browser extension's Remember shows in Settings, Memory, under **Needs
  review**. Read it, then **Accept** or **Delete file**. No model is given it before you accept.

  ![A captured page under Needs review](../web/public/whats-new/capture-held-1.png)

- **Telegram line for a card nobody answered**: Settings, Telegram, switch on **Tell me about a card nobody answered** and set the minutes.
  The line never says what the card asks.

  ![The switch and the minutes](../web/public/whats-new/telegram-unanswered-1.png)

- **When a worker goes off track**: in the Tickets view, the block **Went off** lists a worker that went silent, repeated itself or ignored your
  note. Press the ticket key to open it.

  ![Went off with three worker lines](../web/public/whats-new/worker-signals-1.png)

- **A task says when its branch was pushed**: in a run, the Plan tab shows the ladder of each task: edited, checked, committed, joined,
  pushed, merged by you. The rung **pushed** is filled only when KAgent's own record shows you approved the push.

  ![The ladder of a pushed task](../web/public/whats-new/pushed-rung-1.png)

- **Is the pull request ready?**: switch on Pull requests in Settings, Workflows, Publishing, then on a pushed task type the number and press **Watch**.
  The verdict and what is in the way show there. KAgent only reads the pull request and never merges.

  ![The watch of a pull request that is blocked](../web/public/whats-new/pr-readiness-1.png)

- **Models of llama.cpp on the Disk page**: System, Disk, the card Models, **List**. Each model file and the prompt cache is one row; the model
  in use says so and cannot be ticked.

  ![The models listed on the Disk page](../web/public/whats-new/llama-callers-1.png)

- **One folder for models**: Settings, Models, Local models, **Models folder**. It shows where KAgent keeps every model and whether it is ready. To
  use another disk, make sure the folder already exists there (KAgent never makes it), type its full path, press **Save folder** and confirm.
  KAgent then loads, downloads and keeps models only in that folder; if the disk is not mounted it says so, loads nothing and downloads
  nothing, and **Check again** finds it when the disk is back.
- **Find models stored twice**: System, Disk, **Find duplicate model files**. KAgent reads the models folder (it can take minutes for big
  files; **Cancel** stops it) and lists files with the same content, how much is stored twice, and which are KAgent's. It removes nothing.
- **Move old files**: models KAgent downloaded before, or into the folder you used before, are not loaded until they are moved ("not loaded
  until you move them" in the Library). Press **Look what would move**, read the list (what moves, what is kept and why, the room needed), then
  **Start**. A file leaves the old place only after the new one is proven the same; **Cancel** stops after the file being moved. Files of
  other programs in the folder are never moved or removed.

- **Security checks of your own things**: Settings, **Security checks**, switch it on, add a code folder of yours and press **Run**. Each
  finding says how sure it is and what to do; **Accept** one with a reason and an end date if it is fine. A website can be added and proven
  yours; then three checks look at its certificate, its security headers and files that must not be public. A server of your ssh settings can be
  added and proven the same way; six checks then only read it and never use `sudo`. No findings is not proof of safety: read **Not checked**.

  ![Findings of a code folder](../web/public/whats-new/security-checks-1.png)

- **Deep audit of a repository**: on a code folder of your list, press **Start a deep audit**. A model on this computer reads the code, area by
  area, and a second reading tries to prove each point wrong. It uses at most 200 model requests and 30 minutes and changes nothing. Lines that
  look like a secret are left out before the model sees them. A cloud model reads the code only after you switch that on for this very folder. A
  repository with more than 2,000 text files is refused. What it finds was read, not tested: look at the lines yourself. **Retest** says whether
  the same lines are still there.

- **Watch a server for attack signs**: on a proven server, switch on **Watch this server's logs for attack signs**. About every 5 minutes
  KAgent reads the new lines of its login log and its nginx access log over SSH and raises an alert for password guessing, a login after many
  failures, probing for paths, walking records by number and the like. It only alerts: nothing is blocked and no line is kept. Tick **This
  server is behind a proxy** when the web log holds the proxy's address, and put your own addresses under **Trusted addresses**. No alert is not
  proof that nothing happened. When a log cannot be read for want of rights, the last pass says which group to add your user to; KAgent never
  does that itself.

- **Security checks from your phone**: a paired phone reads the list, the runs and the findings, and can stop a run. Everything else asks for your
  fingerprint or face each time: to add or remove a target, start any check, accept a finding, turn a switch, and to see decoy paths, proof
  tokens, evidence, downloads, what a model wrote about a finding and why you accepted one. The audit log names the phone. Revoke a lost phone under Settings, **Remote access**: a check it
  started stops too. The phone app needs a version that has the security checks.

- **Self test of the checks**: on the page Security checks, press **Run the self test**. Each check is tried on built examples; nothing on your
  list is touched.

- **Hardening guide**: on the page Security checks, press **Hardening guide**. Each point says why it matters, which check covers it (with that
  check's last result for each of your targets) or that you check it by hand, and how. A check that found nothing is not proof of safety.

  Covered by a check:

  - Check only what is yours, and prove it
  - Know what each repository holds
  - No keys or passwords in the code
  - No keys or passwords left in the history
  - No key files in git, no debug or open settings in production
  - A valid certificate and current TLS on every site
  - The browser is told to be careful
  - The site serves no private files
  - Only what must be reached listens
  - Logins over ssh use keys, not passwords
  - Security updates are installed
  - Services run, a firewall is on, containers are kept narrow
  - Secret files are closed to others and the disk has room
  - The server's logs reach back before today

  By hand:

  - A second factor on every admin login
  - Every request for an object checks who owns it
  - Limits per source and per account, with a lock that grows, on login, recovery and sensitive routes
  - Decoy paths on a server whose logs are watched
  - No surprises in the list of subdomains and open services
  - A backup that was restored once as a test
  - Keys have the least rights they need and a date to be changed
  - The packages your products use are updated on a schedule
  - Logs are kept long enough to look back
  - You know who is called and what is switched off when an alert is real
  - Staging is separated from production
  - Nobody shares an account

## When something goes wrong

- A voice session says "Voice error": open Settings, Voice, and check that a live model is chosen and its provider has a key.
- A model is out of quota: a notice says so and KAgent answers with the fallback model when you set one (Settings, Models).
- KAgent never runs `sudo` for you. When root setup is needed it prints the commands for you to run (`kagentd sudoers` in the README).
