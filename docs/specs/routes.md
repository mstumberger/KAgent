# Routes and named credentials

Status: v0.0.3, stage P3 of `plans/providers-and-quota.md` and stage U3 of `plans/provider-usage.md` (local, not committed).
A **route** is a named, ordered list of models for a job. Where a place takes a model it can take a route; a turn answers
with the first entry that is usable now, and moves to the next when a request fails in a way the loop already treats as
"try the fallback". `fallbackModel` keeps working and is read as a two-entry route.

## 0. What this is for, and what it is not

Rotation is for **reliability** and for the owner's **own several credentials**: a work key and a personal key he is entitled to
use, a free and a paid plan of his own, a cloud model and a local one. A route moves on when a limit is reached or a provider
fails: that is what a fallback is.

KAgent does not create accounts, does not cycle identities to multiply a free quota, does not hide which client it is, does not
rotate proxies or addresses and does not raise concurrency to squeeze a quota. Nothing in this stage exists only to evade a
provider's limit, and the page that adds a second credential says so (section 5). The `spread` strategy of the plan (round-robin
over the free quotas) is **not built** for that reason; a route is `ordered`.

## 1. A route (`settings.routing`)

```json
{"routing": {"routes": {"main": {"job": "chat", "entries": [
  {"model": "gemini::gemini-2.5-flash", "credential": "work"},
  {"model": "gemini::gemini-2.5-flash", "credential": "personal"},
  {"model": "ollama::qwen2.5:7b-instruct"}]}}}}
```

| Field | Meaning |
|---|---|
| name (the key) | 1 to 32 characters of `A-Z a-z 0-9 . _ -`; unique |
| `job` | `chat` (the Brain, the fallback, the fast model, a conversation's choice, a subagent profile's model) or `vision` (`visionModel`) |
| `entries[]` | 1 to 8, in order. `model` is a plain model ref `<providerId>::<modelId>`; `credential` is the name of a credential of that provider (section 4), absent for the provider's default key |

A typed section (`RoutingSection`, `deny_unknown_fields`, `rename_all = "camelCase"`): an unknown key or job, a name that breaks the
rule, more than 20 routes, a model ref that is itself a route, a model or provider that does not exist, a model without role `chat`
(for `vision`: without `supportsImage`), a credential that does not exist, and the same (model, credential) twice are refused when
the section is saved. A model that is switched off later stays in the route and is skipped (section 3).

A route is referred to as **`route::<name>`** wherever a model ref is stored: `chatModel`, `fallbackModel`, `fastModel`, `visionModel`,
a conversation's choice, a subagent profile's `model`. `route` is a reserved provider id (a template cannot create it). A ref to a route that
does not exist is an unknown model, as any unknown ref. `liveModel` cannot be a route (the live socket is one connection).

`routing` is a **protected** settings key (`settings_tool/keys.rs`): it adds places where prompts are sent, so the `settings` tool
cannot change it; the owner does, on the Models page.

## 2. Where the ref is resolved

- `ProviderStore::resolve` and `usable` take a route ref: the answer is the first entry that resolves (and is usable, for `usable`),
  in the order the daemon's route book gives now (section 3: not out, not cooling), else the order as written. So the places that ask
  the store for a window, a level or a plain model (the compaction summarizer, the image describer, the screen watch, the subagent
  profile check) work with a route without a line of their own. The store does not know routes: the daemon installs a **route
  source** (`set_route_source`), a function from a name to the ordered concrete refs.
- A **concrete ref** may name a credential: `<providerId>#<credential>::<modelId>`. `split_ref` keeps returning the provider part
  (with the `#name`); `split_account` splits it. `resolve` of such a ref uses that credential's key. Refs with a credential are only
  made by routes; the settings still hold plain refs and route refs.
- The loop (section 3) is the only place that walks a route over a turn.

## 3. The walk of a turn

At the start of a turn (after the config, a subagent's job and the conversation's choice are applied) the loop asks the **route book**
(`kagentd/src/routes/`, behind `kagent_core::agent::routes::Routes`) for the **walk**: the ordered steps the turn may use, each
`{modelRef, contextTokens, maxOutputTokens}`.

1. The candidates are the entries of the Brain's route (a plain `chatModel` is a route of one), then those of `fallbackModel`
   (plain: one, a route: its entries), a ref that appears twice kept at its first place. That is the old two-entry route.
2. An entry is **usable now** when its model exists, is enabled and has role `chat`, its provider is enabled and the model is not
   locked (`ProviderStore::usable`); for a route entry also: the provider has a key (the named credential's key when it names one;
   a local provider needs none); it is not out of a limit (U3, section 6); it is not cooling down (below).
3. **Cooling down**: an entry that failed in a way the loop treats as "try the fallback" (quota, busy, key, unreachable, a locked
   free model; not a request that was too large) cools down for 60 seconds, doubling at each failure that follows without an answer in
   between (2, 4, 8 minutes), at most 30 minutes. A request that answers clears it. A cooling entry is left out of the walk when
   another entry is usable, and is used when it is the only one (a route never ends a turn only because the one model it has failed a
   minute ago). It is tried again once its time has passed: the route returns to the top by itself, with no timer.
4. The first entry is the model of the first request (with its window and output limit, which replace the config's). The rest are
   the **queue**. When the first is not the config's own model, the owner gets one notice that says why ("Gemini (work) is out of
   Requests per day until 09:00 - answering with Gemini (personal)").
5. A request that fails with a class of `agent-loop.md`'s fallback (`compaction.md` section 1: capacity, quota, a rejected key,
   unreachable) first compacts once as before; then the turn moves to the **next entry of the queue** (the entry is removed from the
   queue: **a turn walks a route at most once**, so two entries that keep failing cannot make a loop). The rest of the turn uses
   that entry. The model gets the note it already gets when its model changes ("The Brain is now X", `agent-loop.md` section C),
   the owner gets one notice (the existing text of `models.md` section 5, with the credential's name when there is one), and the
   failed entry is marked cooling. When the queue is empty the turn fails with the model's own error.
6. When nothing is usable the turn does not start a request: it ends with a message that names each entry and why ("main: Gemini
   (work) is out of Requests per day until 09:00; Gemini (personal) kept for you until 09:00; Ollama is not running"). When only
   entries that are unusable for a static reason are left (switched off, no key) and the Brain's own ref is plain, the old behaviour
   is kept: the request goes to it and fails with its own error.

Without a route book (tests of the core) the walk is the old one: the config's fallback, once.

**Unattended work** (the calls whose source is `task` or `subagent`: scheduled tasks, workflow runs, subagents) uses the same walk
with the **reserve** (section 6.2).

## 4. Named credentials (a provider with several keys)

A provider may hold keys besides its own, each with a name:

- `providers.json` has a top-level `credentials: {"<providerId>": [{"name": "work", "apiKey": "", "apiKeyRef": "secret-service"}]}`
  (omitted when empty; the file's version does not change: an older file has none). Each key lives in the desktop keyring like a
  provider's, under the id `<providerId>#<name>` (label "KAgent provider gemini#work"); without a keyring it is in the file (0600),
  as a provider's is. Deleting a provider deletes its credentials and their keyring entries.
- A name is 1 to 32 characters of `A-Z a-z 0-9 . _ -`, unique inside the provider. A credential has no other field: its limits and counters
  are its own (usage.md section 11), the models, address and headers are the provider's.
- **API** (`api.md` section 3): `POST /api/providers/:id/credentials {name, apiKey}`, `DELETE /api/providers/:id/credentials/:name`,
  `GET /api/providers/:id/credentials`. A provider row has `credentials: [{name, hasKey}]`. **No key, not even masked, is in any answer**, any log line, any notice or any
  test output; the notice and the log name a credential by its name only. Deleting a credential that a route names is refused with
  the routes that use it ("work is used by the routes main, night").
- The default key is the provider's own `apiKey`; "without a name the provider's default is used".

## 5. The rule, said on the page

The Add-credential dialog says, in one sentence under the title: "Add a key that is yours to use (a work key and a personal key, for
example); KAgent does not create accounts or rotate identities to multiply a free quota." The same words are in the Models page's
routes card. The dialog asks for a name and a key and nothing else.

## 6. Limits in the walk (U3)

### 6.1 Skip when out

An entry whose provider (or credential: limits are kept per account, `provider#name`) has a limit with level `out` is skipped before
a request is made, until that limit's reset time (a limit with no reset ends ten minutes after it was seen, `usage.md` section 3).
That covers the limits the provider said (headers, the body of a 429, a key's credit) and the owner's known limits counted by KAgent.
Only a limit that is `out` skips; one at 95 % does not. The skip says why, with the limit's name and the time.

### 6.2 The reserve

`settings.usage.reservePct` (0 to 50, default **10**): for unattended work an entry is skipped from the moment any of its limits
with a known total is used to `100 - reservePct` percent (default 90 %), so the last part is kept for the owner's own turns. A limit
with no total (a bare `retry-after`) is not a reserve question: it is out or not. `0` switches the reserve off. Free for the
`settings` tool (it only keeps more for the owner when raised; lowering it is the owner's to decide, as every `usage` key).

### 6.3 Known limits, editable in place

The known limits the owner typed (`usage.md` section 3.3) can be changed where they are: a row's total, unit and window are fields
that save on leaving them (the Add and Remove buttons stay). Nothing else about them changes.

## 7. The record of a turn

Every step of a walk is recorded: `{at, sessionId, turnId, kind, model, why}` (`model` is the concrete ref, so a credential is named by its name) with `kind`: `walk` (the candidates and the
ones skipped with why, once at the start), `chose` (the first step), `failed` (the error class, how long the entry is left out, where the turn went on), `answered`
(an entry that was cooling answers again; an entry that never failed leaves no record). The daemon keeps the last 500 in memory (they are not stored; a restart starts empty) and logs each at info level without any key. `GET
/api/routes/log?session=<id>&turn=<id>` returns them, newest last: the answer to "why did it answer with model X".
Nothing here carries a prompt, an answer or a key.

## 8. API (`api.md` section 12)

- `GET /api/routes` -> `{routes: [{name, job, entries: [{model, credential, providerName, modelName, state: "ready"|"switched off"|"no key"|"out"|"cooling"|"kept for you", until: string|null, why: string}]}]}`:
  the routes with each entry's state now. The routes are written with `PUT /api/settings {"routing": {...}}`.
- `GET /api/routes/log?session=&turn=` as section 7.
- `GET /api/models` gains `routes: [{ref: "route::main", name, job, entries: [{model, credential}]}]`; the lists `chat`, `fast`, `vision`
  stay models only.
- Credentials: section 4.

## 9. The UI

- The chooser (`chooser.md` section 7) shows routes as a first group "Routes" of the providers column, for the places whose job matches.
- Settings -> Models -> Routes holds the card **Routes**: the routes as cards (name, job, the entries as an ordered list with a state
  chip each, move up and down, remove, add an entry through the chooser with an optional credential, Save as you leave a field), "Add route", and the rule of
  section 5. The provider card has a **Credentials** block: the names with Remove and "Add credential" (a dialog: the rule, a name, a key).
- Defaults' four fields offer the routes (the chooser does).

## 10. Tests

Rust (the scripted model and a fake clock): the order of a walk; an entry skipped when out and used again after its reset; a failure
cools an entry down and the route returns to it after the doubling time; the reserve holds an unattended caller back and not an
attended one; `fallbackModel` alone is a two-entry route; a turn walks a route once (two failing entries end the turn with an
error, never a loop); a credential is picked by its name and its key is never in the notice, the log record, the API answers or the
`Debug` of a view; the keyring entry id; the section's validation. Gated: `KAGENT_IT=1`, the loop's fallback path on Ollama.
Web: the chooser's Routes group, the Routes card, the Credentials dialog (the rule, the key never shown after saving), dark and light.

## 11. Not built

`spread`; routes for the live model; per-role routes for workers (workers pick a model through the profile's `model`, which may be
a route); a credential's own base URL or headers; a route inside a route; storing the record of a walk.

## 12. A provider rule per project (H8, v0.0.3, security work)

The owner says, per project, which providers may receive that project's content. Without a rule nothing changes: a project with
no rule, or with the rule `any`, sends where it sends today. The rule is enforced where a request is resolved and sent (the provider
layer), not only in the pickers, and it fails closed: a request that carries a project and whose provider the rule does not allow is
**not sent**, and the turn, the worker or the helper ends with one sentence that names the project, the provider and the rule.

### 12.1 What it protects against, and what it does not (threat model)

Protects against: project content leaving to a provider the owner did not choose for it, by any of the ways KAgent itself picks a
provider: the Brain's first choice, a fallback, a rotation to the next entry of a route (section 3), a worker of a workflow run and its
second worker of a class (`workflows.md` section 19), "Continue with another model" (`workflows.md` section 17.6), a subagent, and the
helper requests of a conversation (compaction, its title, the description of an image, the embedding of a memory search made in its
turn).

Does **not** protect against (said on the page, not only here):

- **A coding agent** (Claude Code, Codex, OpenCode, Antigravity; `coders.md`) talks to its own provider with its own credentials, outside
  KAgent's provider layer: KAgent cannot see or filter that traffic. Under a rule other than `any` a coder is therefore **refused** (at the
  plan gate, at the run's start and when its process would start) unless the rule names that coder profile with an explicit allow and
  the owner's own words for where it sends the project (12.2). The default is refused.
- **Tools that send content elsewhere are not providers**: `web_search` sends its query to the search engine, `web_fetch` sends a URL
  to a site, an MCP server of others receives the arguments of its tool calls, Telegram receives the messages a conversation
  echoes there. Since 12.12 they follow the rule too: in a conversation of a ruled project such a call runs only when the owner allows
  it once on its card, and Telegram gets nothing of a ruled project. The media tools (`create_image`, `create_audio`, `transcribe`) and
  the live voice model talk to providers, so the provider rule decides them (12.12.3). What stays open is listed in 12.12.8.
- **The memory store** is covered by its memories' projects (`memory.md` section 12): a memory keeps the project of the turn that
  wrote it, its vector is made only by an embedding model the rule allows, and it is recalled only into turns whose models the rule
  allows. A memory saved before that has no project and is not covered.
- **Content of a project used in another conversation** is covered for its conversations (the `sessions` tool and `session_search`),
  the skills the agent wrote in its turns, its tickets and its workflow runs, as for its memories (12.11); the names in the time tool, the
  summaries of `list_changes` and KAgent's data folder read with the file tools since 12.12. Still not covered: the shell (12.12.8).
- A provider the rule allows that misbehaves (keeps or trains on what it gets): the rule chooses providers, it does not judge them.
- Content the owner pastes into a conversation that has no project: such a conversation carries none (12.3).
- What was sent before a rule was set or before a conversation moved into a project stays sent.

### 12.2 The rule (`settings.projectRules`)

```json
{"projectRules": {"rules": {
  "/home/o/work/acme": {"mode": "localOnly"},
  "/home/o/work/beta": {"mode": "allow", "providers": ["ollama", "anthropic#work"],
                         "coders": [{"profile": "claude-edit", "sendsTo": "Anthropic, the work account"}]}}}}
```

| Field | Meaning |
|---|---|
| key | the project's folder, absolute. It is made **canonical when it is saved** (symlinks resolved, `.` and `..` gone); a folder that does not exist is refused |
| `mode` | `any` (no restriction, the default for a project without a rule), `localOnly` (providers whose address is local, 12.4) or `allow` (the providers listed) |
| `providers` | for `allow`: provider ids (`ollama`), each allowing that provider with any of its keys, or `<providerId>#<credential>` (section 4), allowing only that named key. An id that names no provider allows nothing. Empty: nothing is allowed |
| `coders` | `[{profile, sendsTo}]`: a coder profile (`coders.md` section 3) the owner allows for this project, and in `sendsTo` (1 to 200 characters, required) where he says it sends the project. Read under `localOnly` and `allow`; under `any` nothing is refused |

At most 100 rules, 32 providers and 16 coders a rule; a profile twice is refused. The section is typed (`deny_unknown_fields`,
`rename_all = "camelCase"`). `{"projectRules": {"rules": {"<folder>": null}}}` removes a rule.

**Protected**: `projectRules` is in the protected keys (`settings_tool/keys.rs`): the `settings` tool refuses to set, widen or remove a
rule; the agent API and its MCP server have no route that writes settings and refuse the `settings` tool (`agent-integration.md`);
`settings.json` is a protected file for the file tools (token-guard.md). The owner sets the rule on the screen (12.8).

### 12.3 What carries a project

A request carries the project of the **folder of the session it is made for** (`SessionMeta.project`, `sidebar.md` section 4):

- **A conversation bound to a project** (the sidebar's projects, `PUT /api/sessions/:id/project`, a new conversation made in a
  project): every request of its turns. The folder is read **before each request**: when the owner moves the conversation, the rule of
  the new folder applies from the next request (and none when it is taken out of its project). What was already sent stays sent.
- **A subagent**: its session has the folder of the session that started it (`agents.md`), so its requests carry the same project.
- **A workflow run**: the run's session has the run's project folder; the planner, every worker and their children carry it, a worker
  in its own worktree too (the worktree is `<project>/.kagent/worktrees/...`, a folder under the project, 12.4).
- **A coder run** carries the folder it is started in.
- **A conversation with no project** carries none and is not restricted. The page says so: "applies to runs and conversations of this
  project".

How it reaches the provider layer: the turn of a session runs inside a task-local scope (`kagent_core::model::CALL_PROJECT`, beside
`CALL_SOURCE`); the loop sets it again around every model request from the folder read then, and the helpers that run outside a turn
(the title, a compaction by hand) set it from their session. When both a turn's scope and a request's scope exist, the request's wins.

The **agent cannot move a conversation out of a project with a rule**: the `sessions` tool's `move` is refused when the conversation's
folder has a rule other than `any` ("... is under the provider rule of project acme: the owner moves it on the sidebar"). The owner can.

### 12.4 Which rule applies, and what "local" means

- The folder of the request is made canonical (a folder that no longer exists is normalized lexically) and compared with each rule's
  folder: the same folder **or a folder under it** (by whole path components: `/w/acme-old` is not under `/w/acme`). When several rules
  contain it, the deepest one applies (the owner's explicit rule for a subfolder). So a symlink to the project, a path with `..` and a
  subfolder all get the project's rule.
- **Local** is the existing rule `kagent_providers::is_local_url` (`chooser.md` section 2), the one function for it: the provider's base
  URL is a loopback, private (10/8, 172.16/12, 192.168/16, fc00::/7) or link-local IP literal, or `localhost`. A host name that needs a
  lookup is not local. A private address counts as local: an Ollama on the owner's network is allowed under `localOnly`.
- The project's name in a sentence is the last component of the rule's folder.

### 12.5 Where it is enforced (every path that sends to a provider)

The one check is `ProviderStore::project_refusal(project, resolved model)` in `kagent-providers`; the daemon installs the source of the
rules (`set_rule_source`), as it installs the route source. When the rules cannot be read, every request that carries a project is
refused ("the project rules cannot be read"); a request with no project is not affected.

| Path | How |
|---|---|
| The Brain's turn (chat, voice pipeline, a task, a Telegram turn) | `ProvidersClient::complete` refuses before the request is built or sent; the walk (12.6) never picks a refused entry |
| A fallback or a rotation (section 3) | the walk leaves out every entry the rule refuses, with the reason in the record; with nothing allowed left the turn ends with the sentence, never with a refused entry |
| A subagent | its requests carry the parent's folder; `start_child` refuses a model the rule refuses before the child exists |
| A workflow's planner and subagent workers | as a subagent; also refused at the run's start and at the plan gate (12.7) |
| H6's second worker, H4's "Continue with another model" | refused at the plan gate (approve) and at the decision; then at start |
| A coder (a worker or `coder_run`) | refused unless explicitly allowed (12.1): in `Agent::start_coder` and again where the daemon starts the process |
| Compaction (in a turn, and by hand) | the summary request carries the session's folder |
| The title of a conversation | the title request carries the session's folder |
| A side question (`side-question.md`) | its request carries the session's folder |
| The vision model (`visionModel` describes an image) | the request carries the session's folder |
| OCR `textFirst` (`ocr.md`) | local OCR; its text goes into the turn's own request, which is covered |
| Memory search inside a turn | the embedding of the query carries the turn's project; a refused embedder is not asked and the keyword hits stand |
| Memory vectors made in the background (after a save, a model change, a rebuild) | each memory's request carries the memory's project (`memory.md` section 12.2); a refused one is not sent, the memory stays saved and is marked "not embedded" |
| A memory recalled into another turn (the prompt, `memory_search`, `memory_get`, the live voice context) | the recall filter (`memory.md` section 12.3): only into turns whose models the memory's rule allows; fails closed. The provider layer cannot do it: it checks the turn's project |
| A conversation, a skill or a ticket of a project given to another turn (`sessions`, `session_search`, the skills index, `load_skill`, a `/skill` message, `tickets list`) | the same decision as recall (12.11): left out, or answered as one that does not exist; fails closed |
| `web_search`, `web_fetch`, MCP servers of others, the browser, chat apps, Google, the screen | asked first in a ruled conversation: the owner allows once (12.12.2) |
| Media tools, the live voice model, pipeline speech | the provider rule on their model or speech provider (12.12.3) |
| Telegram | nothing of a ruled project is sent (12.12.5) |
| Training's teacher model (`training.md`) | a request whose prompt carries an excerpt of the owner's code carries that folder as its project (`CALL_PROJECT`), and `model_refusal` of the folder is checked at Start and before each such request (`training.md` section 18.3); every other request of a run carries no project. Whether an excerpt may go to the teacher at all is training's own stricter rule (loopback only, `training.md` section 18.3), not `local` here |
| The provider's Test button on the Models page | the owner's own request, no project |

The sentence, the end of the turn (the existing "No answer: ..." block with Try again and Choose another model):

- `not sent: project acme allows only local providers; gemini-2.5-flash is at Gemini (https://generativelanguage.googleapis.com/v1beta)`
- `not sent: project beta allows only Ollama, Anthropic (work); gpt-5 is at OpenAI (https://api.openai.com/v1)`
- for a coder: `not started: project acme allows only local providers; the coding agent claude-edit talks to its own provider and the rule does not allow it`

No key, not even a credential's key, is ever in a sentence; a credential is named by its name.

### 12.6 The walk under a rule (section 3)

`WalkAsk` carries the turn's project. An entry the rule refuses is **left out** with the state `not allowed` and the reason in the
record ("skipped gpt-5 (OpenAI): not allowed by project beta's rule"). When the first candidate was left out for the rule, the owner
gets the notice of item 4 ("... is not allowed by project beta's rule - answering with ..."). When no entry is left and one of them was
left out for the rule, the turn ends **before any request** with the sentence of 12.5 for the first refused entry; it never falls
through to a refused entry (the old "static reason, the request goes to the Brain's own ref" of item 6 does not apply to it). The queue
holds allowed entries only, so the move to the next entry (item 5) cannot leave the rule. Should the rule change during a turn, the
provider layer still refuses the next request.

### 12.7 Workflows

- **At the start of a run** (`POST /api/runs`, a schedule, the Brain's `workflow_run`): the planner, the reviewer and the implementer of
  the default class are checked against the project's rule (their model: the step's or the run's `models`, else the profile's, else the
  chat model; a route is allowed when one of its entries is). A refused one refuses the start with the sentence.
- **At the plan gate**: the run's view has `providerRule: {text, refused: [{task, role, worker, why}]}`; the approval card shows each
  refused worker with its reason before approval, and `approve` is refused (409) while a task's worker (its class's implementer, the
  reviewer) is refused. The owner changes the class, edits the plan or the rule.
- **"Continue with another model"** checks the new model: a refused one is a 400 with the sentence.
- **When a worker starts** the checks run again (`start_child`, `start_coder`): a rule set during a run applies to the next worker.
- **The report** of a run says which rule applied: "Provider rule: project acme allows only local providers; every request of this run
  went through it (a request it refuses is not sent)" and lists each task whose worker was refused by it, with the sentence. A run in a
  project without a rule has no such line.

### 12.8 The page (Settings -> Projects: provider rules)

A section of Settings, after Desktop (where the project roots are): the projects (the roots' folders and every folder that has a rule)
in a select, then for the chosen folder:

- the three modes as a radio group: Any provider (no rule), Local providers only, Only the providers below;
- the providers as a checklist with each one's address and a "local" mark, and the named credentials of each as checks under it;
- the coder profiles, each with "Allowed for this project" and the required "It sends this project to" field; unchecked is refused;
- "Not covered by this rule" (12.1): web search and fetch (the query, the URL), MCP servers at an address (tool arguments), Telegram (the
  messages), the media tools (prompts and files), the live voice model, the project's content used in another conversation (12.1),
  coding agents not allowed above;
- the line "Memories of this project are recalled only into conversations whose models this rule allows" (`memory.md` section 12.3),
  and under it the line "Also given to another conversation only where this rule allows its models: this project's conversations
  (the sessions tool and session_search), the skills the agent wrote in it, its tickets." (12.11);
- "Refused now": the Brain's current model and the workflow definitions whose workers would be refused, each with the sentence;
- the line "Applies to runs and conversations of this project; a conversation with no project is not restricted. What was sent before
  stays sent."

`GET /api/project-rules/view?folder=` gives the page what it needs (`{folder, rule, providers: [{id, name, baseUrl, local,
credentials, allowed}], coders: [{profile, tool, allowed, sendsTo}], notCovered: [{what, sends}], refusedNow: {brain, workflows: [{name,
refused}]}}`); the rule is written with `PUT /api/settings {"projectRules": {...}}` (owner only).

### 12.9 Tests

Fake providers on loopback that record every request body: one at a loopback address (local) and one at a name that needs a lookup,
resolved by the test's HTTP client to loopback (not local by the rule, reachable by the test). For each path of 12.5 that is enforced,
a request under a rule reaches only the allowed fake and the refused fake records **nothing** (its count and its bodies); fallback and
rotation skip and end as 12.6 says; `any` changes nothing (the existing tests are unchanged); a conversation moved into a project
mid-way; the coder refusal and the explicit allow; the protected key through the `settings` tool, the agent API, MCP and a file write;
the canonical key (a symlink, `..` and a subfolder get the project's rule; a sibling with a common prefix does not). Web: the page, the
plan gate's refused worker and the chat's refusal block, dark, light and narrow.

### 12.10 Not built

Rules per file or per folder inside a project beyond the deepest-rule match; redaction; the doors that stay open in 12.12.8; a default
rule other than `any` (the owner's decision 9: a default of local only would stop every current project).

### 12.11 A project's rule covers its conversations, skills and tickets in other turns (v0.0.3, security work, the second follow-up)

The provider layer checks the **turn's** project. Content that belongs to project acme and is given to a turn of another project, or
of none, leaves through that turn's models, whatever acme's rule says. Memories were the first such content (`memory.md` section 12.3);
this section closes the others with the **same decision**.

**The decision** (`kagent_core::content_rule::ContentRules::may_receive`, the one function every door below and the memory recall
call): content that carries project P may be given to a turn of scope S (S: the turn's project and every model its text may reach,
`memory.md` 12.3) when

1. it carries no project, or P is the turn's own project folder (the turn's requests are checked under that same rule); else
2. with a scope: P's rule allows every model of S that the turn's own rule does not refuse (`ProviderStore::content_may_reach`);
3. without a scope (a call outside a turn, the live voice model, an outside agent through the MCP server): P has no rule other than
   `any`;
4. rules that cannot be read, no rules installed, or no model of S that resolves: no.

The scope is recorded by the daemon at the start of every turn (chat, voice pipeline, a task, Telegram, a subagent, a workflow
worker: all are turns). A tool call of the **live voice model** or of an **outside agent** is made with no scope (a task-local flag set
around the call in `Agent::execute_call_from`), so a stale scope of the session's last pipeline turn is never used for it: those models
are not providers a rule names, and they get nothing of a restricting project. The model is never told what was left out: no count, no
"withheld", no project name. Origins without a model (the owner's page and its API) are not restricted.

#### 12.11.1 Every kind of content and how it follows the rule

| Content | Carries | Where it is given to a turn | How the rule applies |
|---|---|---|---|
| A memory | `project:` of the turn that saved it (`memory.md` 12.1) | the prompt's related memories, `memory_search`, `memory_get`, the live voice context | left out; `memory_get` answers as for a memory that does not exist (`memory.md` 12.3) |
| A conversation (its title, messages, head) | `SessionMeta.project` | `sessions list` | left out of the list; the "N more" line counts only what is listed |
| | | `sessions read`, `export`, `archive`, `move` by the agent | the same answer as for an id that does not exist ("no session <id> (see sessions list)", or the archive/move sentence for an unknown id): the conversations are filtered before the id is looked up, so it is the same branch |
| | | `session_search` | its file is skipped before it is read: no hit, no title, no snippet |
| A skill the agent wrote | the project of the turn that saved it, in `<config>/skill-projects.json` (skills.md section 13) | the skills index of every prompt (and its "Also available" names), `load_skill` (and the names its error lists), a message that starts with `/<skill>` | left out of the index; `load_skill` answers as for an unknown name; `/<skill>` is sent as plain text, as for an unknown skill |
| | | `skill_save` over it, `skill_delete` of it | `skill_delete` answers as for an unknown name; `skill_save` of that name is refused as "belongs to another project" (skills.md 13) |
| A skill the owner wrote or imported, a bundled skill | nothing | everywhere | not restricted, as before |
| A ticket | its project (`tickets.md` section 2); the Inbox none | `tickets list` with `all_projects` | left out, and not counted in "(N more)"; the turn's own project and the Inbox always |
| | | `tickets update`, `close` | already answered "no ticket <key>" for a ticket of another project (unchanged) |
| A run of a workflow (its title, its tasks, its questions, its report) | the run's project folder | `workflow_status` (one run by id, or the list of every run when the conversation has no project) | left out; a run by id answers as an id that does not exist ("no run '<id>'", the same branch and words) |
| | | `workflow_stop`, `workflow_answer` | the same answer as for an id that does not exist; nothing is stopped or answered |
| | | `workflow_status {scorecard}` | the rows of such runs are left out (a row of a run that is gone cannot be attributed and stays: counts and the names of workers and models only); the labels of a comparison are not in the Brain's text at all (candidates are excluded from it) |
| | | `workflow_run` | **refused at the start** when the run's project is not the conversation's and its rule does not allow the conversation's models: the run's questions, notices and report come back to the conversation that started it, so a start from there would be a door. The sentence names the rule, not the run |
| | | a worker's question, the "needs you" and "ended" notices of a run, sent to the conversation that started it | sent only when the same decision allows that conversation (its own project folder, else the scope of its last turn); otherwise the question goes to the owner at once as a card and the notice goes to the owner only. A conversation of the run's own project always gets them |

#### 12.11.2 The doors that were searched for, and their classification

Every tool or prompt source that reads one conversation's text into another turn:

| Door | Where | Classification |
|---|---|---|
| `sessions list`, `read`, `export` | `kagent-core/src/tools/sessions.rs` (`call`) | closed here |
| `sessions archive`, `move` (the title is in their answers; an id is an oracle) | `kagent-core/src/tools/sessions_edit.rs` (`change`) | closed here (they get the filtered list) |
| `session_search` | `kagentd/src/memory/session_search.rs` (`search`, `scan`) | closed here |
| The skills index in the prompt | `kagentd/src/turn_config.rs` (`skills_index`), `kagentd/src/skills.rs` (`index`) | closed here |
| `load_skill` and the names in its error | `kagent-core/src/skills/tool.rs` | closed here |
| A `/<skill>` message | `kagentd/src/api.rs` (`post_message`), `kagentd/src/skills.rs` (`turn_opts`) | closed here: the scope is computed from the conversation's folder and model before the turn |
| `skill_save`, `skill_delete` | `kagent-core/src/skills/author.rs` | closed here |
| `tickets list all_projects` | `kagentd/src/tickets/tool.rs` (`list`) | closed here |
| `tickets update`, `close` of another project's key | `kagentd/src/tickets/tool.rs` (`update`) | same rule applies and was closed before ("no ticket <key>") |
| Memories | `kagentd/src/memory/` | same rule applies and is closed (`memory.md` 12.3); now through the shared decision |
| A tool call of the live voice model or of an outside agent with a stale scope | `kagent-core/src/agent/calls.rs` (`execute_call_from`) | closed here (no scope for those calls) |
| The digest of a session | `kagent-core/src/session.rs` (`digest`): read for the session's own live voice context and for a subagent or coder of the same session | not a door: the same conversation and project (the live voice model itself is not covered, 12.1) |
| Artifacts and images | `SessionStore::artifact_file(session, id)`, `image_file(session, id)` | not a door: looked up in the calling session only |
| Subagents' results, `agent_wait`, `agent_list` | `kagent-core/src/agent/children/` | not a door: a child carries its parent's folder |
| The importer of other agents' sessions | `kagentd/src/import/` | not a door of its own: the owner's action; the conversations it makes are sessions and follow this section |
| Exports by the owner (the page) | `kagentd/src/api.rs` | not restricted: no model |
| The agent API and its MCP server | `kagentd/src/agent_api/allow.rs` (`NEVER`) | not a door: `sessions`, `session_search`, `tickets`, `load_skill`, `skill_save`, `skill_delete` and the memory tools are refused there |
| `workflow_status` (a run by id, or every run when the conversation has no project) and the questions and reports of a run's workers reaching the session that started it | `kagent-core/src/tools/workflow.rs`, `kagent-core/src/workflow/visible.rs` (`Engine::may_receive_run`, `run_for`, `list_for`, `origin_hears`), `workflow/mailbox.rs` (`ask`), `workflow/drive.rs` (`tell_origin`) | closed here, with the same decision (the engine holds the daemon's `ContentRules`; none installed, as in a rig: nothing is restricted) |
| The time tool's "By project" and "By ticket" | `kagentd/src/tracker/tool.rs` | closed in 12.12.6 |
| `list_changes` | `kagent-core/src/tools/undo.rs` | closed in 12.12.6 |
| The scorecard of workflows | `workflow_status {scorecard}` | closed here (rows of withheld runs are left out) |
| `ui snapshot`, `screen`, `read_text {screen}` | `kagentd/src/ui.rs`, the screen tools | closed in a ruled conversation (12.12.2); open elsewhere (12.12.8) |
| `read_file`, `list_dir`, `search_files`, `edit_file` on KAgent's data folder | the file tools | closed in 12.12.4 |
| `shell` on KAgent's data folder | the shell | **left open**: the agent runs as the owner (`token-guard.md` section 5); the rule is not a sandbox |
| Telegram's approval cards, answers, lists and run updates | `kagentd/src/bots/` | closed in 12.12.5 |

#### 12.11.3 Not covered, and the page

The rule card's "not covered" list after this work: web search and web fetch; MCP servers at an address; Telegram; the media tools;
the live voice model; **what is on the screen or in the page**; coding agents not allowed. 12.12.7 shortens it again. The row "This project's content used in another conversation" is gone: what of it
follows the rule is said by the line of 12.8.

#### 12.11.4 Tests

Fake providers on loopback that record every request body (`project_rules/fake.rs`), and tool-level tests. For each door: a turn whose
models acme's rule refuses gets nothing of acme (the tool's output, and the body that reaches the fake: no title, no text, no skill
name, no ticket key or title); acme's own turn gets everything; a turn the rule allows gets it; rules that cannot be read withhold;
`sessions read` of a withheld conversation is the same text and status as one that does not exist; the live voice model and an
outside agent get nothing of acme even after an allowed pipeline turn in the same session; the agent cannot change or clear a skill's
project by `skill_save`, `skill_delete`, the file tools, the shell or the agent API. A mutation check: `may_receive` made to answer
yes fails tests at every door. Projects without a rule: every existing test of these tools passes unchanged.

### 12.12 A project's rule at every door (v0.0.3, security work, the third follow-up)

Two ways remained for a project's content to leave past the provider layer: a conversation of a ruled project **sends** to a place
that is not a provider (a search engine, a site, an MCP server of others, a chat app, Telegram, a media or voice model, the screen
read by a model), and a ruled project's content **reaches another turn** through a tool that 12.11 did not close (the time tool,
`list_changes`, KAgent's own data read with the file tools). This section closes both. A conversation with no project, and a
project with no rule or the rule `any`, behave exactly as before; so does everything when no project has a rule.

"A ruled conversation" below: a session whose folder (12.3; a subagent's and a worker's is their parent's or their run's) has a rule
other than `any`, or any session with a folder while the rules cannot be read (fail closed). It is the conversation's own folder that
decides, for every caller: the Brain, a subagent, a worker, the live voice model and an outside agent alike.

#### 12.12.1 Every tool has a decision (`kagent_core::doors`)

`door_of(name, input)` gives each tool one of:

| Door | Meaning | Tools |
|---|---|---|
| `Inside` | stays on this machine or reaches only the turn's own models, which the provider layer checks | the system, kernel, services, hardware, change, router, network, security tools; `write`, `write_file`; the agent's own tools (todo, plan, ask, `tool_search`, settings, usage, local models, market, tasks, notify, widgets, terminal UI actions); `open` of a file; `read_text` of an image, a file or an artifact; the code graph's MCP tools |
| `Own` | the tool decides with the rule itself | `sessions`, `session_search`, the memory tools, the skills tools, `tickets`, the workflow tools, `agent_*`, `coder_run` (12.5, 12.11); `time`, `list_changes`, `undo_change` (12.12.6); `create_image`, `create_audio`, `transcribe`, `recipe_run` (12.12.3) |
| `Outside` | sends what the model wrote to a place the rule does not name | `web_search`, `web_fetch`, `research`, MCP tools of servers the owner added, `browser`, `message`, `calendar_change`, `calendar_events`, `calendar_report`, `place_search`, `open` of an `http(s)` address |
| `Screen` | a picture or the text of the screen or of KAgent's page: which projects it shows cannot be decided | `screen`, `screen_watch`, `ui` (`snapshot`, `state`, `logs`), `read_text {screen}`, `windows` (window titles) |
| `Files` | decided by the path (12.12.4) | `read_file`, `list_dir`, `search_files`, `edit_file` |
| `Unbounded` | commands as the owner, or text typed into another program: not covered (12.12.8) | `shell`, `terminal`, `input`, `clipboard` |

A tool with **no decision** (a new one) is refused in a ruled conversation: "not executed: <tool> has no decision about project rules
yet, so it does not run in a conversation of a project with a rule". A test walks the core's registry and every name `group_of` knows,
and fails for a tool without a decision.

#### 12.12.2 `Outside` and `Screen`: the owner allows once

In a ruled conversation such a call is checked **at execution**, after the hooks and before the permission engine's own decision: it
raises its card whatever the permission mode, a stored rule or a session allowance says, and the card can be allowed **once only**
(no "for this conversation", no Always; by click only: the card carries `clickOnly`, and the broker refuses an allow by voice, either
voice engine, Telegram or a stored rule, in every mode; a no from any of them denies it). A lookup the tool does for its card (`prime`,
such as `calendar_change` reading the event at Google) waits behind the same door: it runs only where the door lets the call pass.
Its reason names the rule and what goes where, never the
content: `project acme allows only local providers; web_search sends the search query to the search engine, which the rule does not
cover: allow it once?`. A denial, or a place where no card can be raised (a research run), ends the call with one sentence:

    not executed: project acme allows only local providers; web_search would send the search query to the search engine, which the rule does not cover (the owner can allow it once on its card)

Amendment 2026-12-16, night (the owner's decision, `voice.md` section 12): in `full`, from the owner's own voice session, such a card
is said out loud when it appears and his plain spoken yes allows it once; the broker takes that yes only when the daemon passes the mode
`full` at that moment. Everywhere else (other modes, Telegram, a stored rule) the click stays the only allow.

A card of a ruled conversation never goes to Telegram (12.12.5).

**Which conversation's rule.** The conversation's own folder, else the nearest parent's (at most 8 parents up). A record on the way that
cannot be read, or a chain longer than that, cannot tell its project: while any project has a rule (or the rules cannot be read) such a
conversation is treated as under a rule ("the project of this conversation cannot be told"). With no rule anywhere it is as before. The tool is still offered to the model: the refusal is at execution.

What each sends: `web_search` the query to the search engine; `research` the question, as queries, to the search engines and the addresses to the sites; `web_fetch` and `open` the address to the site; an MCP tool its arguments
to the server; `browser` addresses and typed text to the pages of the owner's browser; `message` the text to a person in a chat app;
the calendar tools the event's words or the query to Google; the `Screen` tools what is on the screen or in the page, which may show
another project.

#### 12.12.3 Media and voice: the provider rule on their model

- **Media** (`create_image`, `create_audio`, `transcribe`, the media steps of `recipe_run`): `Media::authorize` asks
  `ProviderStore::project_refusal(project, "<provider>::<model>")` for the conversation's folder **before** anything is counted or
  spent. A refused model ends the call `not done` with the sentence of 12.5 (`not sent: project acme allows only local providers;
  gpt-image-1 is at OpenAI (https://api.openai.com/v1)`). A speech provider (`transcribe`) is decided as pipeline speech below.
- **The live voice model**: at each connection of a live session (`live/mod.rs`, before the socket to the model opens) the session's
  folder is read; when its rule refuses `liveModel` the session does not connect and its status is `error` with the sentence. A voice
  session with no project is unchanged. A conversation moved into a ruled project during a live session is decided at the next
  connection (the roll of section 7 of `voice.md` reconnects at least every 10 minutes): stated limit.
- **Pipeline voice**: the Brain is a provider request (12.5). Speech-to-text and text-to-speech are not in the provider store: under
  `localOnly` one is allowed when its address is local (12.4: `is_local_url`), under `allow` when its id (`openai`, `groq`, `local`)
  is in the rule's `providers`. Otherwise the session does not start: `not started: project acme allows only local providers; speech to
  text is at OpenAI (https://api.openai.com/v1)`.

#### 12.12.4 KAgent's own data through the file tools

KAgent's folders (`<data>` and `<config>`, config.md section 1) hold every project's conversations, tickets, runs, memories, the
journal and the audit. For `read_file`, `list_dir`, `search_files`, `edit_file` and `read_text` of a file (`image.file`; an image or
artifact of the conversation is its own) the path is made real (links resolved) and:

- a file of one conversation (`<data>/sessions/<id>.jsonl`, `<id>.meta.json`, `<id>/...`) is given as that conversation's content
  (12.11 decision: its folder, the call's scope);
- any other path in `<data>` or `<config>`, or a search over a folder above them that would go into them (no `rg`, or no hidden
  folder on the way), is given only when **every** ruled project allows the call's turn (the 12.11 decision for each);
- otherwise nothing changes.

A refusal: `not executed: <path> is KAgent's own data and holds the content of projects under a rule, which is not given to this
conversation; the owner reads it on KAgent's pages`. No card: the owner has the pages. The shell is not covered (12.12.8).

The conversations folder `<data>/sessions` is protected against the write tools like `<data>/runs` (`hooks/protect.rs`): a write
there always asks, so a model cannot take the project, and its rule, off a conversation by rewriting its record. The other tools that
take a path were checked: the media tools take ids of the conversation's own files, `open` and `open_in_editor` hand a file to a
program without reading it into the conversation; only `read_text` reads a file, and it has this door.

The export folder `~/Documents/KAgent/runs` (`workflows.md` 33.1) is KAgent's data too: a path **in** it is given under the same condition as
`<data>/runs`. A search from a folder **above** it is not refused for it: `search_files` leaves the folder out (an exclude glob after the
model's own for `rg`, and the rows from it are dropped, which is what holds for `grep`, whose `--exclude-dir` takes only a bare folder
name). A sandboxed worker's search without a path is judged as its own folder, not as `~`.

#### 12.12.5 Telegram

Telegram is a place the rule does not name, so nothing of a ruled project goes there:

- an approval card of a ruled conversation: the chat gets `A request waits for you in the window: a project's rule keeps it off
  Telegram.`; the card stays in the window;
- the answer of a turn of a ruled conversation (a Telegram conversation the owner moved into a ruled project): `The answer is in the
  window: a project's rule keeps it off Telegram.`;
- `/sessions` and `/tickets` leave out the conversations and tickets of ruled projects; `/runs` and the run messages (the live
  message, questions, decisions, the end) leave out runs of ruled projects, so a run of such a project is followed in the window only.

Run results reach Telegram only through these paths (`workflows.md` section 21).

#### 12.12.6 The time tool, `list_changes`, `undo_change`

These answer with names and one-line summaries of other conversations, so each item is decided by the 12.11 decision with the call's
scope:

- `time`: a work block whose folder's project the turn may not receive is counted into one entry `withheld by a project's rule
  <duration>` in "By project", and its ticket into the same entry in "By ticket" (a key worked on in any withheld block of the day is
  withheld). The evidence of a day shows such a block with its times and one item `withheld by a project's rule` in place of its project and items; items
  not in a block are shown only when every ruled project allows the turn. The planned worklog rows and the Jira hours of a withheld
  key say `(withheld by a project's rule)` in its place. Totals stay whole: the hours add up, so the withheld part is said, without a
  name. This is the one place where the model learns that something was withheld (12.11 says nothing otherwise), because a total
  that does not add up would be wrong.
- `list_changes`: a change made in a conversation the turn may not receive is left out, and a last line says `Some changes are not
  listed: a project's rule keeps them from this conversation.` `undo_change` of its id answers as for an id that does not exist, and
  its card shows nothing of it. `what_changed` lists KAgent's own changes with the same filter and ends with the same line.
- The other readers of the journal, the conversations and the tracker were checked: the routes of the owner's pages (`/api/changes`,
  the diff, the tickets' change list) are the owner's; an outside agent sees only its own token's changes; the conversations reach a
  model through `sessions`, `session_search` and the saved outputs, decided in 12.11; the tracker reaches a model only through `time`
  (its settings are screen only).

#### 12.12.7 The page

The rule card's "not covered" list becomes: commands (the shell and the terminal) run as the owner; what is typed or copied into
another program; the screen watch running in the background; coding agents not allowed below. The line of 12.8 gets a second line:
"In this project's conversations: web, MCP servers, the browser, chat apps, Google and the screen are asked first and allowed once by
you; media and voice only with models this rule allows; Telegram gets nothing of it; the time tool and the list of changes elsewhere
withhold it."

#### 12.12.8 What stays open, and why

- **The shell and the terminal** run commands as the owner; a command can read or send anything (token-guard.md section 5). The
  rule is not a sandbox.
- **Typing and copying into another program** (`input`, `clipboard`): what that program does with the text is its own.
- **The screen outside a ruled conversation**: a conversation of another project or of none may see the screen while it shows a
  ruled project; deciding it would stop the screen in every conversation once any project has a rule (the owner's "a project without
  a rule behaves as today").
- **The screen watch in the background** sends frames to its model with no conversation behind it; its start by the tool is covered.
- **Content a rule let into another turn** (12.11, a turn whose models the rule allows) can be sent out by that turn's tools, which
  are decided by that turn's project.
- **A conversation moved into a ruled project during a live voice session**: decided at the next connection (12.12.3).

#### 12.12.9 Tests

For each door a test that fails on the old code: a call in a ruled conversation is refused at execution with the sentence (the fake
destination records nothing), a click on "allow once" runs it once and the next call asks again, a project without a rule and a
conversation without a project run as before. Media and the live model: a refused model is not called; an allowed one is. The file
tools: a session file of acme from a turn of beta, a ticket file, a search over the data folder. Telegram: the card, the answer, the
lists and a run of acme never reach the fake Bot API. The time tool and `list_changes` with acme's blocks and changes. The walk over
every tool name (12.12.1).
