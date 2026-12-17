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
