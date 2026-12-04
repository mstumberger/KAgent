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
- Settings -> Models gets a card **Routes** after Defaults: the routes as cards (name, job, the entries as an ordered list with a state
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
  to a site, an MCP server at an address receives the arguments of its tool calls, Telegram receives the messages a conversation
  echoes there, the media tools (`create_image`, `create_audio`, `transcribe`) send their prompt or file to the media provider, the live
  voice model gets what is said on its socket. The rule does not block them in this version: the page lists them as "not covered by
  this rule" with what each sends. A rule that claims more than it enforces is worse than a narrow one. The plan's sketch for H8 says
  the same ("tool calls that reach the network are outside it").
- **The memory store** is covered by its memories' projects (`memory.md` section 12): a memory keeps the project of the turn that
  wrote it, its vector is made only by an embedding model the rule allows, and it is recalled only into turns whose models the rule
  allows. A memory saved before that has no project and is not covered.
- **Content of a project used in another conversation** other than a memory: a conversation of the project read with the `sessions`
  tool or found by `session_search` from another conversation, a skill the agent wrote in the project's turn (the skills index is in
  every prompt), the project's tickets read from another project's turn, the titles of its conversations in a `sessions` list. They
  reach the other conversation's model under that conversation's rule, not this one's (12.10).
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
| The vision model (`visionModel` describes an image) | the request carries the session's folder |
| OCR `textFirst` (`ocr.md`) | local OCR; its text goes into the turn's own request, which is covered |
| Memory search inside a turn | the embedding of the query carries the turn's project; a refused embedder is not asked and the keyword hits stand |
| Memory vectors made in the background (after a save, a model change, a rebuild) | each memory's request carries the memory's project (`memory.md` section 12.2); a refused one is not sent, the memory stays saved and is marked "not embedded" |
| A memory recalled into another turn (the prompt, `memory_search`, `memory_get`, the live voice context) | the recall filter (`memory.md` section 12.3): only into turns whose models the memory's rule allows; fails closed. The provider layer cannot do it: it checks the turn's project |
| `web_search`, `web_fetch`, MCP at an address, Telegram, media tools, the live voice model | **not covered** (12.1) |
| Training's teacher model (`training.md`) | carries no project (a skill, not a project); not covered |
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
- the line "Memories of this project are recalled only into conversations whose models this rule allows" (`memory.md` section 12.3);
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

Rules per file or per folder inside a project beyond the deepest-rule match; redaction; blocking `web_search`, `web_fetch`, MCP,
Telegram or the media tools under a rule; a rule that follows content copied out of a project into another conversation (the
`sessions` tool, `session_search`, skills, tickets and titles of 12.1; memories are covered, `memory.md` section 12); a default rule other than `any` (the owner's decision 9: a default of local only would stop every current project).
