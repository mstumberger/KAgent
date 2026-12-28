# Spec: models of every kind and their artifacts (X1 to X4)

Status: v0.0.3. Plan: `plans/multimedia-models.md` (local, not committed). Depends on: `models.md` (the model entry, the
dialog, Fetch models), `chooser.md`, `vision.md` (the image store: Artifacts reuse it and its rules),
`voice-providers.md` (the speech providers that `create_audio` and `transcribe` call), `usage.md`, `agent-loop.md` section B,
`bots.md`, `ui-performance.md`. The glossary word is **Artifact**: a file a model made, kept with the conversation and its
provenance. Long jobs, video and music are section 9 (X5). Prices, budgets and recipes are section 8 (X6).

## 1. X1: capabilities on models

A model says what it takes and what it makes. The kinds are `text`, `image`, `audio`, `video`.

```json
{"id": "gpt-image-2.5", "roles": ["image"], "capabilities": {"input": ["text", "image"], "output": ["image"], "tools": false, "reasoning": false}}
```

- `capabilities` on a model entry is what the OWNER set (every key optional: a key left out is not an override). Where a
  provider's list says more, `details` carries `inputs` and `outputs` (the list's modalities mapped to the four kinds) and
  `imagePrice` (USD per image, when the list gives it).
- **Effective capabilities**, first that says: the owner's `capabilities`; the list's modalities (`details.inputs`,
  `details.outputs`; OpenCode `modalities.*` as `image/png` -> `image`, OpenRouter `architecture.*_modalities`); the shipped
  rules by id (`discovery::roles_from_id`'s table plus `tts`, `transcribe`, `whisper`, `imagen`, `image`, `banana`, `veo`
  read as their kinds); else text to text. `config.supportsImage` adds `image` to the inputs. `tools` and `reasoning` are the
  owner's value, else the list's, else the resolved config's.
- `GET /api/providers` gives every model `capabilities` (the owner's), `effectiveCapabilities` (all four keys) and
  `capabilitiesFrom`: `"owner"`, `"list"` or `"rules"` for the input and output kinds.

### Roles are derived

`roles` stays a stored list (so nothing that reads it changes) but it is a view:

- `chat` = text in and text out, `image` = image among the outputs, `live` = what the id or the list says is realtime;
  `embedding` models have no output kind and no role. Derivation happens whenever the capabilities change (a Fetch, the dialog).
- The owner's override: a `roles` change through the API pins the row (`rolesPinned: true`): its `chat` and `live` are then
  kept as set, whatever the capabilities say. `image` is never pinned: it follows the outputs.
- **Migration** (`providers.json` schema version 4, in memory at the load, written at the next save): for each row, the
  roles `chat` and `live` that derivation would give are compared with the stored ones; where they differ the row is pinned
  as it was. So every model keeps exactly the roles it had; the only new role is `image` for a row whose effective outputs
  hold `image`, and it is given to nothing that could not make images. A test loads a provider file of the schema of today
  and asserts this.

### Jobs

- `imageModel` (a setting, like `visionModel`): a model whose roles hold `image`; `PUT /api/settings` refuses another (400).
- Speech has no model setting: `create_audio` uses the TTS provider and `transcribe` the STT provider of
  `voice-providers.md`.
- `GET /api/models` gains the list `image` (models with the role `image`, enabled, provider enabled) and every row gains
  `makes: ["image"]` (its effective output kinds). The chooser filters a job's list by what the job needs (`imageModel`: makes
  images; `visionModel`: accepts images; chat: text in and out) and has a chip "Makes images".
- The model dialog shows "Accepts" and "Makes" as switches (text, image, audio, video each); a switch that comes from the
  provider's list says "from the provider's list"; saving writes `capabilities` (only what differs from the list).

## 2. X2: Artifacts

```json
{"id": "9f3a...", "kind": "image", "mime": "image/png", "bytes": 182044, "width": 1024, "height": 1024, "seconds": null,
 "madeBy": {"provider": "openai", "model": "gpt-image-2.5"}, "prompt": "an icon for the tracker", "at": "2026-11-29T10:12:00+01:00"}
```

- `kind`: `image`, `audio` or `document` (a PDF, `ocr.md` section 12.6). `madeBy` is `{provider, model}` of the model, or `{provider: "upload", model: ""}` for a file the
  owner added. `prompt` is the text the artifact was made from. `width` and `height` are for images, `seconds` for audio when
  it is known (WAV: from the header).
- Storage: `<data>/sessions/<sessionId>.artifacts/<id>.<ext>` and `<id>.json` (the above), beside `<id>.images`. Deleted with
  the conversation. Never in the session's JSONL, except the marker line below.
- Images: the limits and the re-encoding of `vision.md` section 1 (8 MB as received, longest side 1568 px, PNG for few colours
  else JPEG 85, no metadata). Audio: WAV, MP3, OGG, WebM, M4A or FLAC, at most 24 MB; the bytes are kept as they are.
  A PDF (first bytes `%PDF-`, kind `document`, mime `application/pdf`): at most 40 MB, kept as it is, read only by `read_text`.
  Other types are refused with 415, a bigger file with 413.
- A conversation holds at most 200 artifacts; the 201st is refused with the reason (delete the conversation, or the oldest
  first by hand).
- API (`api.md`): `POST /api/sessions/:id/artifacts` (multipart `file`; audio only: images stay with `/images`) answers the
  artifact; `GET /api/sessions/:id/artifacts/:artifactId` serves the bytes (bearer token, `Cache-Control: private`, `Content-Type` as
  stored); `GET .../:artifactId/meta` the JSON; `POST .../:artifactId/telegram` sends it to the Telegram owner chat (section 2.1).
- The marker: a tool that makes artifacts ends its result with one line per artifact, `::artifact{id="<id>" kind="image"
  w="1024" h="1024"}` (audio: `kind="audio" s="3.2"`). The transcript turns the markers into cards under the tool call; the
  model reads the id (it names it in `create_image.from` and `transcribe.audio`).
- Card (`web/src/components/ArtifactCard.tsx`): an image with a reserved box from `w` and `h` (at most 320 px wide), a click opens
  the full view (the lightbox of the message images); audio with a player (native `<audio controls>`) in a box of fixed height;
  under both: what made it ("provider / model"), the prompt (one line, the title holds all), **Save** (the browser writes the
  file: an `<a download>` over the fetched blob) and **Send to Telegram** (only when Telegram is set, and only on the click).
- Artifacts are never sent anywhere by themselves. A model does not get an artifact's bytes back: only when the owner attaches
  it to the next message (an image then is an image of that message under the rules of `vision.md` section 2). `create_image.from`
  and `transcribe.audio` send the bytes to the provider that tool names, and so ask first.

### 2.1 Telegram

`POST .../telegram` sends the file to the owner's chat through the bot (`sendPhoto`, `sendVoice` or `sendDocument` as the type
asks); 409 when the bot is off, 502 with the reason when Telegram refuses. It is the only way an artifact leaves: the click of
the owner.

## 3. X3: `create_image`

`create_image {prompt, size?, n?, from?}` (group `media`, on for chat, off for voice by default). A mutating tool, risk medium, side
effect network: it costs money and sends the prompt to the image model's provider.

- `prompt`: required, 1 to 4000 characters. `size`: `WxH` (one of 256x256, 512x512, 1024x1024, 1024x1536, 1536x1024, 1792x1024,
  1024x1792) or left out for the provider's default. `n`: 1 to 4 (default 1). `from`: the id of an artifact or an image of this
  conversation, for an edit; refused with the reason when the model does not take images in (`capabilities.input`).
- Asks the first time in each conversation (`ask_first`; "for this conversation" covers the later calls); every call from voice or
  Telegram asks. The card names the provider and the model, the prompt in full, `n`, and the estimate when the model's
  `imagePrice` is known ("2 images, about $0.08"); local models ask for nothing.
- No `imageModel` set: `not done: no image model is set. Next: ask the owner to pick one in Settings -> Models -> Model settings.`
- Adapters (`kagent_providers::images`): one trait, `ImageMaker` (`generate`, `edit`). `OpenAiImages` speaks the OpenAI-compatible
  endpoints, `POST <base>/images/generations` (JSON: model, prompt, n, size, `response_format: b64_json`) and `POST <base>/images/edits`
  (multipart). A result is `b64_json` (decoded) or a `url`; a URL is fetched through the web guard (`web/guard.rs`: no loopback,
  no private address) with a cap of 8 MB and 20 s, and from a LOCAL provider only from the provider's own host (a local server
  that serves its own files). The cloud adapter and the local endpoint are the same adapter on two providers: a provider whose
  base address is a loopback or private address is the local endpoint (the owner types it when he adds the provider; no key).
- Errors map to the classes of the providers (`usage/errors.rs` words): 401 and 403 key, 429 quota, 5xx busy. A content refusal
  (400 with `error.code` `content_policy_violation` or `moderation_blocked`, or a message that says the prompt was refused) is
  reported as that: `not done: <Provider> refused the prompt (<its reason>). Next: change the request; do not try to get around
  the refusal.`
- Results are artifacts made by `{provider, model}`. Text of a success: `made 2 images, shown to the owner. <markers>`.
  Part done (some of `n` failed): `partly done: ...`. Counted in the usage counters under the provider and the model (one
  request, `CallSource::Tool`).
- The prompt is shown on the card before the first image of a conversation (the approval card). Later images in the same
  conversation run under the session allowance when the owner chose "for this conversation".

## 4. X4: `create_audio` and `transcribe`

- `create_audio {text, voice?}` (group `media`): speech through the TTS provider of `voice-providers.md` (`Speech::speak`), kept as
  an audio artifact (`audio/mpeg`, or `audio/wav` when the provider answers raw PCM). Text 1 to 1500 characters. It does not play
  by itself. `voice` is one of the provider's voices (the catalog's list), else the provider's setting. Asks like `create_image`
  when the provider is not local (the text goes to it). Counted as `tts`.
- `transcribe {audio, language?}`: `audio` is the id of an audio artifact of this conversation (made, or uploaded). The STT provider
  of `voice-providers.md` (`Speech::transcribe`); the text comes back with the language and, when the provider says it heard little,
  `Low confidence: check it before relying on it.` Asks like `create_image` when the provider is not local (the audio goes to
  it). Counted as `stt`.
- Upload: a button beside the paperclip (the paperclip itself stays for images: its accepted types are pinned by the vision suite) and a drop
  on the conversation take audio types within 24 MB; the file is stored as an artifact of kind `audio` and the composer adds a line to the
  message so the model has its id: `[audio file <id>, <seconds> s: <name>]`.

## 5. Files

```
crates/kagent-providers/src/capabilities.rs     kinds, owner's override, effective, derived roles, rules by id
crates/kagent-providers/src/images.rs, images/  ImageMaker trait, OpenAiImages
crates/kagent-providers/src/price.rs            Price, Unit, Quantity: the estimate arithmetic (X6)
crates/kagent-core/src/session/artifacts.rs     store, limits, delete with the session
crates/kagentd/src/api/artifacts.rs             the routes
crates/kagentd/src/media/                       the tools (create_image, create_audio, transcribe), the cell, the fetch of URLs
crates/kagentd/src/media/{estimate,budget,recipe}*.rs  the estimate, the budgets and the ledger, the recipes (X6)
web/src/components/ArtifactCard.tsx, artifact.css
web/src/settings/sections/models/Capabilities.tsx
```

## 6. Tests

- Providers: the list's modalities map to kinds (the recorded OpenCode and OpenRouter lists); effective capabilities by source;
  the migration test on a stored file of schema 3 (every `chat` and `live` row keeps its roles, no row gains a role it cannot
  fill; idempotent); derived roles after a capability change; the adapter against a fake server on loopback (`b64_json`, `url`,
  an edit, 401, 429, the content refusal).
- Core: an artifact round-trips; the image limits and 415 and 413; the cap of 200; delete with the session.
- Daemon: the routes (upload, serve with `Cache-Control: private`, meta, 404, 415); the tools end to end against the fake
  servers (the approval, the session allowance, the prompt on the card, the counters, the wording of every result); the setting
  `imageModel` is refused for a model that cannot make images.
- Web (`scripts/test-media-web.py`): the dialog's switches, the chooser's chip and the image job, an image card with its full
  view, an audio card with its player, Save, the approval card with provider and model; dark and light.

## 7. Fixtures

No request goes to a provider in a test. The request and answer shapes of the image endpoints are FROM DOCUMENTATION (the
OpenAI API reference, "Create image" and "Create image edit"), marked so in the tests; the lists of OpenCode and OpenRouter are
the recorded ones already in `crates/kagent-providers/tests/fixtures/`.

## 8. X6: prices, estimates, budgets and recipes (v0.0.3)

Plan decision 3 of `plans/multimedia-models.md` ("the media budget") is taken here: the owner sets a limit per day and per month, per
currency. A limit per conversation is section 8.8. A price is what the OWNER typed, what a provider's own list said (`imagePrice`), or
the template's `mediaPrices`. **Changed by X5 (2026-12-19, the owner's decision 2 of `plans/plan-media-jobs.md`)**: until then the shipped
templates carried the field and no value; now the `gemini` template carries the documented prices of its video and music models (section
9.7, from documentation, not recorded), so a video is not "price unknown". Every other
template still carries none.

### 8.1 Money and prices

- **Money** is a whole number of micro-units (1 unit = 1 000 000 micro-units) of one currency, `i64`, never a float; a currency is a
  code of three capital letters (`USD`, `EUR`). Amounts are typed and stored as decimal TEXT (`"0.04"`, at most 6 decimals, 0 to
  1 000 000); a value that does not fit is refused when it is set. There is no conversion between currencies and no exchange rate:
  each currency has its own budget and its own spent total, and a second currency is shown as a second row.
- **A price** is `{"unit": "image", "amount": "0.04", "currency": "USD"}`. Units: `image` (each picture made), `megapixel` (each
  million pixels of the pictures made), `second` (each second of audio heard), `kchars` (each 1000 characters spoken), `request` (each
  call). Which unit a tool takes: `create_image` `image` or `megapixel`; `create_audio` `kchars` or `request`; `transcribe` `second`
  or `request`; `create_video` `second` (each second of video asked for) or `request`; `create_music` `request` or `second` (a music call
  has no known length, so a per-second price is "price unknown" for it). A price whose unit the tool cannot use is refused when it is set (400) and is "price unknown" when it is read from a
  file. `amount` `"0"` is a price: declared free.
- **Where a price lives, first that says** (a model that is local has only the first):
  1. images: `capabilities.price` on the model entry (`providers.json`, the model dialog: the owner's word about the model, saved with the rest of
     its `capabilities`; refused with 400 in a unit an image model cannot use). Speech: `settings.media.speechPrices`,
     keys `tts:<providerId>` and `stt:<providerId>`.
  2. the provider's list: `details.imagePrice` as USD per `image` (`ModelDetails`, a cloud provider only). Speech: `sttPrice` and
     `ttsPrice` of the voice catalog entry (`catalog.json`; a field, empty in every shipped entry).
  3. the provider template: `mediaPrices` (model id to price; read through the provider's `templateId`; filled only for `gemini`'s
     video and music models, section 9.7).
  A cloud model with no price is **price unknown**. A local model (loopback or private address) with no price of the owner's is
  **free**. A price the owner typed on a local model counts (a metered server of his own).
- Estimate (`kagent_providers::price::Price::cost`), integer arithmetic on micro-units, rounded UP to the next micro-unit:
  `image`: `n * amount`. `megapixel`: `ceil(n * width * height * amount / 1 000 000)`; a call with no `size` assumes 1024x1024 and the
  estimate says "(assuming 1024x1024)". `kchars`: `ceil(characters * amount / 1000)`. `second`: `ceil(milliseconds * amount / 1000)`
  with the milliseconds of the audio artifact rounded up; an audio file whose length is not known makes it price unknown. `request`:
  `amount`. The sum is saturated at `i64::MAX`.
- Texts: `estimated 0.04 USD` (an amount shows at least 2 decimals and at most 6, trailing zeros after the 2nd cut), `price unknown`,
  `free`. Never "0" for an unknown price, and never `$` (the currency code is shown).

### 8.2 Where the estimate shows

The tool's assessment summary ends with `, estimated 0.08 USD for 2 pictures` or `, price unknown`; the preview of the approval card
has an `Estimate:` line with the same text plus `Budget left: 1.92 USD today, 17.92 USD this month` when a budget is set for that
currency. `transcribe` with a per-second price shows the estimate in the preview only (the assessment cannot read the file). The
result of a call says `estimated 0.08 USD` or `charged 0.077 USD` on its own line before the markers. The card of a local call has no
estimate. Asking is unchanged (section 3): a budget never makes a paid call ask less (the plan's "unless the owner set a budget that
it fits in" is not taken: a call that spends money asks the first time in each conversation whatever the budget).

### 8.3 Budgets

- `settings.media.budgets`: `{"USD": {"day": "2.00", "month": "20.00"}}`: per currency, each window optional. A limit is above zero; no
  entry for a currency means no budget in it. `settings.media` is a protected section: only the owner sets it, on the screen
  (`PUT /api/settings`); the `settings` tool refuses every key under it and no agent route reaches it.
- Windows are the day and the month of the machine's local time, taken from the clock of the usage hub (`UsageHub::now_local`, the
  same one the counters use: `usage.md` section 2). A call counts in the window it STARTED in.
- Ledger: the table `media_spend` in `<data>/usage.sqlite` (the usage store: the same file, the same clock, pruned with it after 13
  months): `id, day, month, currency, micro, state (held|done), estimated, kind, provider, model, source, session, at`. `held` is a
  reservation made before the call, `done` what it cost. Both count as spent. A `held` row left by a crash becomes `done` at the next
  start (it may have been sent). A call with an unknown price on a budget-free setup is a `done` row with currency `""` and 0
  micro-units, counted as "unpriced".
- **Before the call is sent** (`reserve`, one transaction under the store's lock, so two calls at once cannot both pass a limit only
  one fits): spent(window) + estimate must be at most the limit, for the day and for the month; if not the call is refused and nothing is
  sent. The refusal names the budget and what is left (8.5). After the call: a success is settled with what was **charged** when the
  provider's answer says so (a USD `usage.cost` in the image answer, shape from documentation, read only when the price's currency is
  USD), else with the estimate and `estimated = 1`; an error, a refusal of the provider or a stop releases the reservation (nothing
  is charged for a call that gave nothing); a part done is settled in full.
- A free call (8.1) is not held, not counted and never refused. A call with a price of its own that is above zero is held whether the
  model is local or not.
- **Unknown price**: when any budget is set (in any currency) a call whose price is unknown is refused (the budget cannot be kept);
  with no budget set an attended call runs, after the card that says "price unknown".
- **Unattended** (the call's session has the origin `task`, `subagent`, `run`, `alert` or `telegram`, or the turn's call source is
  `task` or `subagent`): the plan is silent, so the strictest reading is taken: a paid call is refused unless (1) its price is known,
  (2) a budget exists for its currency (a day or a month limit), and (3) it fits in it. It cannot raise a budget, since nothing it can
  call sets one; a refusal says so and the next step is the owner's. Free calls are not affected. Voice and the chat are attended.
- `GET /api/media/budget` (`api.md`): `{budgets: [{currency, day: {limit, spent, left, estimated, over}|null, month: {...}|null, spentToday, spentMonth}], unpriced:
  {today, month}, day, month}` (amounts as decimal text; `estimated` is the part of `spent` that is an estimate). A currency that
  has spend and no budget is listed with `day` and `month` null.

### 8.4 Refusals

All are `not done: <what>. Next: <next>.` and nothing is sent.

- Over a limit: `the daily media budget of 2.00 USD would be passed: 1.90 USD is spent today (0.30 USD of it estimated), 0.10 USD
  is left and this call is estimated at 0.20 USD`. Next: `tell the owner; the budget is his to change in Settings -> Models -> Media and recipes.
  Do not try another model or a smaller call to get around it`. `monthly` for the month. The day is checked first.
- No budget for unattended work: `an unattended call may only spend inside a media budget, and none is set for USD`. Next: `tell the owner
  (Settings -> Models -> Media and recipes); do not retry`.
- Unknown price: `the price of flux (Pictures) is not known, so the media budget cannot be kept` (attended, a budget is set) or `... so an
  unattended call cannot be allowed` (unattended). Next: `ask the owner to type its price in the model's dialog`.

### 8.8 A limit per conversation (v0.0.3)

Decision: one conversation that runs away (a model that makes pictures in a loop, a long chat that keeps asking) must not use the whole day's budget. Two limits, both the owner's,
both optional, both in `settings.media` (a protected section: the screen only, never the `settings` tool or an agent route):

- **Cost**: `settings.media.budgets.<CURRENCY>.conversation`, decimal text above zero like `day` and `month` ("1.50"). What the conversation has spent is read from the ledger rows of
  its session (`media_spend.session`, held and done, all of the conversation's life, not a day or a month). It is checked in the same transaction as the day and the month, after them
  (`Which::Conversation`). A conversation limit alone is NOT a budget for unattended work (8.3, rule 2 still wants a day or a month limit), but it applies to every call.
- **Count**: `settings.media.maxPerConversation`, a whole number 1 to 10 000, absent for no limit: how many calls of `create_image`, `create_audio`, `create_video` and `create_music` one conversation may make, free
  calls and local models included (a loop of free pictures fills a disk). `transcribe` makes no media and is not counted. A call counts from the moment it is allowed; it stops
  counting when it is released (an error, a refusal of the provider, a stop) and counts once settled. The calls are the table `media_made(id, session, kind, at)` of `usage.sqlite`
  (one transaction with the check, pruned with `media_spend`: a conversation older than that starts counting again, said here and accepted). The count is checked first.
- **Refusals** (8.4 form, nothing sent): `this conversation has made 5 pictures and sounds, which is the limit of 5 the owner set`; `the media budget of 1.50 USD for this conversation would
  be passed: 1.40 USD is spent in it (0.20 USD of it estimated), 0.10 USD is left and this call is estimated at 0.20 USD`. Next: `tell the owner; the limit is his to change in Settings ->
  Models -> Media and recipes. Do not try another model, a smaller call or a new conversation to get around it`.
- **The notice**: when a call is refused by one of these limits, the daemon sends one toast per conversation and limit (`Notice{level: "warn", key: "media:conversation:<session>:<count|cost>",
  session_id}`): "Media limit of this conversation reached: <the refusal>. Raise it in Settings -> Models -> Media and recipes." A second refusal in the same conversation merges into the open toast.
- **The owner's way to raise it**: the card Media (Settings -> Models -> Media and recipes): a field **Per conversation** in each currency row and a field **Calls per conversation** ("no limit" when empty);
  saved with the budgets. A raised limit applies to the next call, also in a conversation that was stopped by it.
- Tests (`media/tests_budget.rs`, the fake provider): the count limit refuses call N+1 with nothing sent and counts free calls; a released call does not count; `transcribe` is not counted;
  the cost limit is per conversation (a second conversation is untouched), is checked after the day and the month, and a raise opens room; both limits through the settings validation
  (zero, negative, 10 001, a typo); the toast once per conversation; the section stays protected; the web card (`scripts/test-media-web.py`): both fields, one PUT.
Not verified: a real provider's charges against a conversation limit.

### 8.5 Recipes are skills

A recipe is a named, reusable way to make one kind of media: the tool, the settings, a prompt template with variables. It is stored as
a **skill** (`skills.md` section 12), so the skills library lists, edits, imports, shares and switches it like any other, and its rules
(who writes, the card of `skill_save`, imported skills off until the owner switches them on) apply unchanged. The body of the skill
holds a fenced block `recipe` of JSON, after the human text:

```json
{"tool": "create_image", "model": "", "settings": {"size": "1024x1024", "n": 1},
 "template": "A flat icon of {{subject}}, plain background, no text", "variables": [{"name": "subject", "description": "what the icon shows", "required": true, "default": ""}]}
```

- `tool`: `create_image` or `create_audio`. `settings`: for images `size` and `n` (the same limits as the tool), for audio `voice`.
  `model` (images only): empty uses the `imageModel` setting; else a model reference that must resolve to an enabled model of an enabled
  provider with the `image` role. A recipe carries no price and no currency: an unknown field is refused (`deny_unknown_fields`), so a
  recipe cannot set what a call costs, and a `model` that the owner has not configured is refused at the run, never created.
- `template` (1 to 4000 characters) holds `{{name}}` places, `name` being `[a-z][a-z0-9_]{0,31}`; any other `{{` or `}}` in a template
  is refused when the recipe is saved and when it is run (there is no expression, no include and no filter). `variables`: at most 8, each
  `name`, `description`, `required`, `default` (text, at most 200 characters; a value of the call at most 1000).
- **Substituting is plain text and one pass**: each place is replaced by the variable's value (the call's, else the default; a missing
  required one refuses the run), and the result is never read again, so a value that holds `{{other}}`, `../../x`, `$HOME` or `~/.ssh`
  stays those characters in the prompt. Nothing reads a file or a setting. Control characters other than a newline are removed from a value.
- **Run**: the tool `recipe_run {name, variables}` (group `media`) renders the template and goes through the code of the tool
  the recipe names: the same assessment (provider, model, estimate), the same card and rule key, the same limits, estimate, budget,
  unattended rules and artifacts as a direct call. It runs a recipe only when the skill is enabled and not shadowed. The card shows the
  rendered prompt in full. The chat route is the slash command: `/<recipe-name> <what the owner wants>` loads the skill, whose body tells
  the model to call `recipe_run`.
- **Save as recipe**: on a successful call in the chat (a button on the card of the made picture or speech) the page offers a recipe
  with the call's tool, size or voice and prompt as the template, no variables; the owner names it, edits the template to put variables
  in, and Saves (`POST /api/media/recipes`, which writes the skill for the owner through the skills API).
- API (`api.md`): `GET /api/media/recipes` (every skill that holds a `recipe` block: name, description, source, enabled, the parsed
  recipe or `problem`), `POST` (name, description, recipe), `PUT /:name`, `DELETE /:name` (the owner's skills only, as `skills.md`
  section 5: an imported or bundled recipe is changed or removed on the Skills page), `POST /:name/render {variables}` (the prompt, the
  estimate and what is left; sends nothing).
- **Security**: a recipe is text that becomes a prompt for a paid model, so an imported, a source's or an agent-written recipe is data
  until the owner accepted it: imported and sourced skills are OFF until he switches them on (a disabled recipe does not run); an
  agent's `skill_save` shows the whole text on its card. Variables are text only, as above. A recipe never names a provider that the owner
  has not configured, never carries a price, and the tool it names asks first like a direct call. A recipe's text never leaves the
  machine except as the prompt of that one call.

### 8.6 The page

Settings -> Models -> Media and recipes gets a card **Media**: the budgets (a row per currency with a day and a month limit, a bar of spent
over the limit with "spent, left", `estimated` marked, a second currency as a second row, "Add a currency"), the speech prices, and the
unpriced count; and a card **Recipes**: the list (name, tool, template, variables), Run (opens the chat with `/<name> ` in the
composer), New, Edit, Delete. The price of a model is typed in its dialog (unit, amount, currency). The approval card shows the estimate
(its summary and preview are the daemon's text).

### 8.7 Tests

Providers: the arithmetic of every unit and its rounding, the decimal parse (6 decimals, 7 refused, negative, huge, `1e3`), a price of
a unit the tool cannot use, `capabilities.price` through the providers API, the catalog fields empty and the template's only in `gemini` (9.7). Daemon: estimate per tool incl. price
unknown, free and assumed size; the ledger across midnight and a month's end with an injected clock; the refusal sentences; a fake
provider that records calls sees none after a refusal; two calls at once with room for one; the charged amount and the estimated
mark; a release after an error; unattended per origin; protected keys through the `settings` tool and the agent API; the recipe
parser (every refusal), the substitution with `{{`-style and path-like values, the model that is not configured, the run through the
same budget, listing and writing through the skills API. Web (`scripts/test-media-web.py`): the Media card with its bars, the price
in the model dialog, the Recipes card, the estimate on the approval card; dark and light.

## 9. X5: video, music and long media jobs (v0.0.3)

Plan: `plans/plan-media-jobs.md` (local); facts: `plans/facts-media-jobs.md` (the documentation pages read 2026-12-19; every provider
shape here is FROM DOCUMENTATION, NOT RECORDED). The owner's decisions 1 to 10 of the plan are taken as written there. Not built: editing
and extension (`previous_interaction_id`), upscaling, 360p, 1080p and 4k, lip sync, reference video and audio, stems, seeds, URI delivery,
webhooks, any ffmpeg (no transcode, thumbnail, duration probe or remux), recipes for video and music, xAI and OpenRouter video, ElevenLabs
Music (decision 6: a later item).

### 9.1 Providers

- **Video: Gemini Omni Flash** (`gemini-omni-1.2-flash`, 3 to 15 s with sound, 720p). **Music: Gemini Lyria** (`lyria-4`, `lyria-3.5`,
  `lyria-3-clip-preview`). One adapter serves both: the Interactions API of the Gemini provider (decision 1).
- The adapter (`kagent_providers::jobs`, trait `MediaJobs`: `submit`, `poll`, `cancel`, `delete`; `GeminiInteractions`):
  - base = the provider's base address with a trailing `/openai` removed (`https://generativelanguage.googleapis.com/v1beta`);
    `POST <base>/interactions`, `GET <base>/interactions/{id}`, `POST <base>/interactions/{id}/cancel`, `DELETE <base>/interactions/{id}`;
  - the key only in the header `x-goog-api-key` (never `?key=`, never in a log, an error, a job row or a notice); header
    `Api-Revision: 2026-05-20`; an HTTP client that follows no redirect (a 3xx is an error);
  - only a provider whose template is `gemini`, or whose host is `generativelanguage.googleapis.com`, runs a job; any other provider is
    refused with the reason before anything is counted (not from documentation: the safer default).
- Request body: `{"model", "input", "background": true, "store": true}` plus, for video, `"response_format": {"type": "video",
  "aspect_ratio": "16:9"|"9:16", "resolution": "720p", "duration": "<n>s"}`; music leaves `response_format` out (the default MP3). `input`
  is the prompt as a string, or for a video with a reference image `[{"type": "text", "text"}, {"type": "image", "data": <base64>,
  "mime_type"}]` (the shape of the image part is not from documentation: the reference names the content type only).
- **Background refused (decision 8)**: whether Omni takes `background: true` is not said. If the create answers 400 and its error
  is the documented `INVALID_ARGUMENT` whose field violation is `background` (or whose message says background is not supported), the
  call is sent once more without `background` and the runner holds that one synchronous call (timeout 15 min).
  Such a job has no remote id: a restart loses it (`lost`) and it counts as spent; the card says so.
- Answers: an interaction `{id, status, steps, usage, errors[]}`; `status` `in_progress` is running; `completed` carries the result inline
  as an object with `mime_type` (`video/mp4`, `audio/*`) and base64 `data` (music: also `output_audio.data`); `failed` carries
  `errors[].code` and `errors[].message`; `cancelled`, `incomplete`, `requires_action` and `requires_continuation` end the job (the last
  three as `failed`: KAgent takes no action a job asks for).
- **Blocks**: Lyria reports a lowercase block code, one of `prohibited_content`, `recitation`, `safety`, `blocklist`, `content_blocked`
  ("Blocked requests are not billed"). Where the code sits is not said: KAgent reads it from `errors[].code`, or from any string field of a
  `completed` or `failed` interaction with no media that equals one of the five, or from a foreground 400 whose `error.message` or
  `error.status` names one. A block is the state `refused` with `not done: Google refused the prompt (<code>). Next: change the request;
  do not try to get around the refusal.` A Lyria block releases the hold; an Omni block keeps it as spent (decision 4).
- Errors of a request: 401 and 403 key, 429 quota, 5xx busy, 400 `INVALID_ARGUMENT` other (its message, cut to 300 characters).

### 9.2 The job and its states

A **media job** is one paid call that runs longer than a tool call. It is a row of the table `media_jobs` in `<data>/usage.sqlite` (the
ledger's file, lock and clock): `id` (`mj_` and 8 hex), `session`, `kind` (`video`|`music`), `provider`, `model`, `remote_id`, `state`,
`spend_id` (its `media_spend` row), `made_id` (its `media_made` row), `micro`, `currency`, `unpriced`, `sync`, `prompt`, `params` (JSON:
`seconds`, `aspect`, `resolution`, `instrumental`), `artifact`, `error`, `attempts`, `next_poll_at`, `created_at`, `deadline_at`,
`updated_at`. Never a key.

- States: `submitting` -> `running` -> `downloading` -> `done`; the other ends are `failed`, `refused`, `cancelled`, `timed_out`, `lost`
  (a call cut by a restart) and `paid_not_stored` (the provider finished, the file could not be kept). Every change is one SQL update with
  the state it expects (`WHERE id=? AND state=?`): a cancel and a finished poll cannot both win. **An ended job never moves again**
  (review 2, MU1): every move names its `from` states and `from` is always an open state (`submitting`, `running`, `downloading`); the
  one way out of an end is the owner's Retry, `paid_not_stored` -> `downloading`. The store checks the pair `(from, to)` against this
  table (`MOVES` in `usage/media_jobs.rs`, review 3), so a move off the table never happens, whatever a caller asks. The one move outside
  the table is the sweep at the open of the store (Restart, below): a synchronous `downloading` job becomes `lost` there in one SQL update,
  as `submitting` and synchronous `running` ones do, since no task follows it after a restart (review 4, N2). The moves:

  | to | from |
  |---|---|
  | `running` | `submitting` (the id came back, or the synchronous call started); `running` (the synchronous call gave its id) |
  | `downloading` | `running` (a poll said `completed`); `paid_not_stored` (Retry only) |
  | `done` | `downloading` |
  | `failed` | `submitting` (a refusal of the submit); `running`, `downloading` (a poll that says failed, an error) |
  | `refused` | `submitting`, `running`, `downloading` |
  | `cancelled` | `submitting`, `running` (the owner, a deleted conversation); `downloading` (a deleted conversation); `running`, `downloading` (a poll that says cancelled) |
  | `timed_out` | `running` |
  | `lost` | `submitting`; `running` (a synchronous call that was sent and failed) |
  | `paid_not_stored` | `running`, `downloading` |

  A tick reads the row again under the job's lock and leaves a job that is no longer open; the owner's Cancel takes the same lock, so a
  poll in progress finishes first; it waits at most 2 s for it, as the deletion of a conversation does, and then ends the job without the
  lock (every move is compare-and-set, so the poll's own move loses and leaves nothing; review 3, S1).
- **Submit** (the tool call): the open-job limits (9.4) and a `submitting` row in one transaction -> `media.authorize` (the budget hold and
  the count, section 8) -> the row gets the hold -> POST -> `running` with the remote id. The tool returns at once with the job marker. An
  answer of the provider that refuses the call (a key, a quota, a 400, a block) ends the job with nothing to poll: the hold is released
  (a Lyria block too); an Omni block keeps it. A POST that got no answer (a timeout after it was sent) ends `lost` and spent: it may have
  been made. So does a create that was ACCEPTED (a 2xx) and that KAgent cannot use: an answer that is not JSON, too large, with no id
  while the job runs, or a disk error while it is read (`JobError::Accepted`); when its id was read, one best-effort cancel is sent. The
  answer's top-level `id` is taken as soon as the reader passes it, so an answer that breaks after it (cut, not JSON, a disk error) still
  names its job (review 2, SH7); an answer refused for its size before it is read names none.
- **The submit is never cut by its tool call** (review 1, M1): the POST and every line of bookkeeping after it run in a task of their own
  that the tool call waits for; a tool call that times out (150 s) or a stopped turn drops only its wait. The daemon keeps the ids of the
  submits on their way in memory; a job still `submitting` 180 s after its start (the adapter's 120 s and a minute) whose submit no task
  follows any more (the task died) is ended `lost` by the runner, spent, and frees its slot. A submit still on its way is never swept,
  whatever the clock says (a suspend, a jump of the clock): its own task ends it, once. A restart is handled at the open of the store
  (below). A result that comes back for a job that was cancelled or deleted meanwhile is not kept: its files are removed and the
  interaction is cancelled and deleted at the provider (review 2, SH1).
- **Locks**: one lock per job, not one for the runner: a poll, a keep, a submit that finished at once, the owner's Cancel and the forgetting
  of a conversation take the job's own lock, so a 100 MB download of one job never holds up another. Each tick runs in its own task and
  skips a job whose lock is taken. A lock leaves the map only when nobody holds it any more (the map's copy is the last) and its job is not
  open; it is never taken from a task that holds it or waits for it, and an ended job never gets a new one (review 3, S2).
- **A deleted conversation never waits** (review 2, SH5): each of its jobs is ended `cancelled` under its lock, waiting at most 2 s for a
  poll in progress; past that it is ended without the lock (the poll's own move then loses and leaves nothing: no download, no folder, and
  an artifact it had just made is taken away again) and the runner removes its row, and the conversation's folder, once the poll lets go
  of that very lock (kept with the job, never a fresh one; review 3, S2). Nothing is said to a conversation that is being deleted, nor to one
  whose record is gone (a line stored there would make its log again; review 4, S1). A cancel that loses because a poll moved the job
  meanwhile is tried again on the row as it is now, at most 3 times. At the start of the runner, the rows of a conversation that is gone
  are deleted (its prompt is not kept) with its artifacts folder: an open one is settled as spent and cancelled and deleted at the
  provider, a `paid_not_stored` one deleted there. **Gone means its record is not found** (review 4, M1): a record that is there and
  cannot be read or parsed (a read error, too many open files, a file an older KAgent cannot parse) leaves its jobs and its folder as they
  are, with one line in the daemon log; the runner removes a folder by the same rule. The provider's cancel and delete go
  from a task of their own, so `DELETE /api/sessions/:id` answers in about 2 s at most per busy job.
- **Money once**: the settled mark of a job and its ledger row (done with the estimate, the unpriced row, or the hold and the count
  released) change in one transaction (review 2): a ledger that cannot be written leaves the job unsettled, never marked with its hold.
- **Interaction ids**: their form is not documented. An id is kept when it is not empty, at most 512 characters, has no control character
  and is not `.` or `..`; it is percent-encoded as one path segment (every byte but letters, digits, `-`, `_`, `.`, `~`), so `a/b` is
  `a%2Fb` and no id leaves `/interactions/`.
- **Poll** (one runner for the daemon, a tick every 2 s): each `running` or `downloading` job whose `next_poll_at` passed is asked
  `GET /interactions/{id}`. The waits are 10 s, then 1.5 times the last up to 60 s (10, 15, 22.5, 33.75, 50.625, 60, 60, ...; no interval is
  documented). A transient error (5xx, timeout, no connection) counts `attempts` and keeps polling; 401, 403 and 404 end it `failed`.
  A result that arrived is kept or stays retryable (review 2, SH2), and the first download happens while the job is still `running`, so
  the same holds there: an answer KAgent could not keep on this machine (a full disk, a write or a rename that failed, too many results:
  `JobError::Storage`) ends `paid_not_stored`, never `failed`, and is never deleted at the provider; an answer cut while its body was read
  (`JobError::Cut`) is transient. While the job is `running` (no answer said `completed`), cuts and other transient errors only keep it
  polling; they never end it early (review 3, S3, chosen: they count toward the 5 only in `downloading`), and the deadline decides. A
  `running` poll resets the count. A `downloading` job
  (the result is paid: after a `completed` poll, or the owner's Retry) has a deadline of its own, 10 minutes, and at most 5 transient
  errors or polls that still say running in a row: then it ends `paid_not_stored` and the owner can retry it (the count starts again at 0).
- **Deadline**: video 20 min, music 10 min after the submit. One last poll is made first: a job that finished in the last wait is kept as
  any finished poll is (and an answer that could not be kept is `paid_not_stored`); an answer cut while its body was read (a 200 whose body
  broke: it may be the result) ends `paid_not_stored`, retryable and not deleted (review 3, S3); only a job still running, a busy provider
  (5xx) or no answer at all is cancelled at the provider and ends `timed_out`, spent. Any other answer is handled as on any poll.
- **Money** (decision 4): `done`, `failed`, `cancelled`, `timed_out`, `lost`, `paid_not_stored` and an Omni `refused` settle the hold with
  the estimate (`estimated`); only a Lyria `refused` and a refusal of the submit release it. A job with an unknown price on a setup with no
  budget is an unpriced row at its end, as an image call is. Every ledger row of a job names the source of the turn that asked (`chat`,
  `voice`, `task`, ...: the job row keeps it in `source`), never a fixed `chat` (review 1).
- **Restart**: at the open of the store every `submitting` job, and every synchronous `running` one, becomes `lost` (spent: the hold is
  settled with the estimate; an unpriced one writes its unpriced row then, once, as it would have at an end while KAgent ran), and the
  sweep of held rows (section 8.3) skips the hold of every job still `running` or `downloading`, so the
  money of a live job stays held. The runner then goes on with those jobs; a `downloading` one is polled again (a stored interaction answers
  the result inline again). `.part` and `.body` files of a job are removed at the start and on every failure.
- **Download once**: the answer of a `completed` poll is read with a cap (video: 140 MB of answer for at most 100 MB of video; music: 34 MB
  for 24 MB) into `<artifacts dir>/<job>.body`, and the base64 of the result is decoded in pieces into `<job>.part`. The JSON reader holds
  the base64 text of one result in memory while it is decoded (at most the answer cap, 140 MB for a video); the decoded bytes go straight
  to the file and are never held whole (review 1: the earlier "never a second copy in memory" was not true of the base64 text). **One
  answer is decoded at a time** for the whole daemon (review 2): the gate holds only the decode, never the network (review 3, M1), and its permit is held
  by the decode's own blocking task, so it is let go only when the decode really ends (review 4). The
  body streams to `<job>.body` on disk with no wait, inside the request's own time limit, and only then does the job wait for the gate
  before the JSON reader runs, with no network timer running; so a create that waits for another job's download is never cut off after
  the provider accepted it. So the peak is about twice the answer cap, about 280 MB for a video, whatever the number of jobs. A result that comes
  back for a conversation deleted meanwhile leaves no `.part` and no folder. Then `running` -> `downloading`, the type check of 9.5, the rename into the artifact, `downloading` -> `done` with the
  artifact id, the hold settled, and (decision 5) `DELETE` of the interaction at the provider. A store that fails is `paid_not_stored`: the
  money counts, the interaction is kept, and the owner's Retry (`POST /api/media/jobs/:id/retry`; 409 `busy` while KAgent has its 4 open
  jobs or the conversation its 2, since a retried job is open again; the checks and the move are one transaction) polls once more, with a
  deadline of 10 minutes of its own, while the provider keeps it
  (paid tier 55 days, free tier 1 day). No archive or container is unpacked or parsed beyond its first 16 bytes. A second poll of a `done`
  job stores nothing.
- **Cancel**: the owner's `POST /api/media/jobs/:id/cancel` (a `submitting` or `running` job; a `downloading` one is already finished
  and paid and is being kept: 409): `POST /interactions/{id}/cancel` at the provider, the state `cancelled`, the hold spent. Deleting the
  conversation cancels its open jobs first: it waits for a job that is being kept (its lock), a `downloading` job ends `cancelled` with its
  money spent (it was paid), so no hold is left; a keep that finds its row gone or moved removes its file and puts nothing back.
  A stop of a turn does not cancel a job (the tool call already returned; the card's Cancel does).
- **Telling**: each change of state sends `AgentEvent::MediaJob {jobId, sessionId, state, artifact?}` (api.md); the end tells the session as
  a background task does (`Agent::notify`): `[Media job mj_1a2b3c4d done: video 9f3a..., 10 s]`, `[Media job mj_1a2b3c4d failed: <reason>]`,
  `[Media job mj_1a2b3c4d refused: <code>]`, `[Media job mj_1a2b3c4d cancelled]`, ... It is fixed text and the job's fields: data, never
  instructions; the model gets the artifact id, never the bytes.

### 9.3 Tools

- `create_video {prompt, seconds?, aspect?, from?}`: `prompt` 1 to 4000 characters; `seconds` 3 to 15 (default 10); `aspect` `16:9`
  (default) or `9:16`; the resolution is not an input: always 720p (decision 3). `from`: the id of an image artifact or an attached image of
  this conversation, as a reference image, refused when the model does not take images in.
- `create_music {prompt, instrumental?}`: `prompt` 1 to 4000 characters; `instrumental: true` adds the line `Instrumental only, no vocals.`
  to the prompt (there is no field for it).
- Both: group `media` (so off for voice by default, decision 10: the default of `settings.voice.toolGroups` is `VoiceSection::default`
  in `crates/kagentd/src/sections/voice.rs`, `desktop`, `tasks`, `system`, `network`; a test there checks it), mutating, side effect network, risk medium. **A cloud job asks every
  time** (review 1, M3, decided): `always_ask` and `full_asks`, so it asks in every mode, full control included, and no remembered Always,
  no allowance "for this conversation" and no tool override Allow answers it; the card offers Allow once and Deny only (no Always, no This
  session). This differs from `create_image` (which asks the first time in a conversation) on purpose: a job costs up to a dollar a call,
  and a loop of calls would otherwise be bounded only by the budget caps. The card always shows the model, the length and aspect (video)
  and the estimate, or `price unknown` with why. The rule key carries the length and aspect (`create_video gemini::gemini-omni-1.2-flash
  10s 16:9`), so even a rule could never stretch a short approval to a long job. The summary says the price before its first comma, so live
  voice, which reads a summary up to a clause, always says it (review 2, SH3): `make a 10 s video for an estimated 0.70 USD with
  gemini-omni-1.2-flash (Gemini), 16:9, 720p; the prompt goes to Gemini: "..."` (`for an unknown price` when it is not known); music
  `make a piece of music for an estimated 0.10 USD with lyria-4 (Gemini); ...`. The card (preview): Provider, Model, the prompt in full,
  `Length: 10 s, 16:9, 720p` (video), `Estimate:` and `Budget left:` as section 8.2, and for a job `It runs in the background; a restart of
  KAgent does not lose it.`
- **No unattended media jobs in this version** (review 2, SH4, decided): nobody answers a card in a task, a workflow, a subagent or an
  outside agent, so the tools are `attended_only` and the agent refuses them there before any card; `start_job` refuses them again
  (`not done: a paid media job is not started from a task or schedule: it asks the owner every time, and nobody answers there; this version
  runs no media job unattended.`), whatever budget is set. A conversation whose record cannot be read gets
  no paid job (fail closed, review 3), with its own words (review 4, S3): `not done: this conversation's record could not be read, so no
  paid job is started; the daemon log has the reason.` and one line in the log. Telegram is the owner writing: the job is asked there on a card with its price (or `price unknown`), and an
  approved card is the owner's answer, so from Telegram a job is attended and needs no media budget (review 3, S4, decided). No budget is
  needed only from these three origins: a chat, a voice conversation and Telegram; an alert conversation keeps the rule of 8.3 (a known
  price and a budget in its currency; review 4, S2, decided). The budget, if one is set, and the conversation limits of
  `media.authorize` (8.3, 8.8) hold as from the chat. An outside agent never gets the tools (`NEVER` of agent-integration.md, and the group
  `media` is not eligible), so no proposal, pre-approved or not, can name them. A job counts in `media_made` like a picture.
- **The provider's words are data**: every tool result that carries them (a refusal, an answer that could not be used, an error, the end of
  a job that ended at once) has them inside `<untrusted-provider-text>`; a marker's name inside them is broken in any case (review 2, SH6),
  and every `<` and `>` inside them is `‹` and `›` (review 3), so they open or close no tag.
- No model set: `not done: no video model is set. Next: ask the owner to pick one in Settings -> Models -> Model settings (Video model).` (music:
  `Music model`).
- Result: `started video job mj_1a2b3c4d (10 s, 16:9); it runs in the background and the owner sees it on its card. You are told when it
  ends.` then the cost line (`estimated 0.70 USD`) and the job marker `::job{id="mj_1a2b3c4d" kind="video"}`.
- Limits (decision 9): at most 2 open jobs (`submitting`, `running`, `downloading`) per conversation and 4 in all; the next one is refused
  before anything is counted or sent: `not done: this conversation has 2 media jobs running, the most there can be. Next: wait until one
  ends, or ask the owner to cancel one on its card.` (`KAgent has 4 media jobs running` for the whole.)

### 9.4 Settings and capabilities

- `videoModel` and `musicModel` (top level like `imageModel`, model refs, empty for none; protected from the `settings` tool: they choose
  where prompts go and what is spent). `PUT /api/settings` refuses a `videoModel` whose effective outputs do not hold `video`, and a
  `musicModel` whose outputs do not hold `audio` or whose id is a speech or live one (`tts`, `-live`, `native-audio`, `realtime`).
- Rules by id: `gemini-omni` takes text and images and makes video (before the other rules; `qwen3.8-omni-flash` keeps text to text);
  `lyria` makes audio (as before). `discovery::roles_from_id` gives `gemini-omni` no chat role.
- No stored role `video` or `music` (a deviation from the plan, which named them; the lists below read the capabilities, so no row of
  `providers.json` changes and no migration is needed). `GET /api/models` gains the lists `video` (enabled models whose outputs hold
  `video`) and `music` (outputs hold `audio`, not speech or live).
- Settings -> Models -> Model settings: **Video model** and **Music model**, each with the chooser filtered by the list and a chip "Makes video"
  or "Makes music".

### 9.5 Artifacts: video, and the checked put

- `ArtifactKind::Video`: `video/mp4`, extension `mp4`, at most 100 MB (decision 7), `seconds` from the request (no probe), no width or
  height. Marker `::artifact{id="<id>" kind="video" s="10.0" aspect="16:9"}`.
- `SessionStore::put_artifact_file(session, path, expect, made_by, prompt, seconds, aspect)`: the file the JOB made, checked against the kind the
  job expects by its first 16 bytes: a video needs `....ftyp` with a major brand on the video allow list (review S5: `isom`, `iso2` to
  `iso6`, `mp41`, `mp42`, `avc1`, `M4V `, `dash`, `qt  `), so a HEIC or AVIF picture in the same box is not a video and an audio-only
  brand (`M4A `, `M4B `, `M4P `, `F4A `) is not either; music needs one of the six audio types, and an `ftyp` file is audio only with an
  audio brand. A mismatch is 415 and a file over the cap 413, never guessed; the `.part` file is removed on any refusal. The file is
  renamed into place (copied when the rename crosses file systems), never read into memory. The 200-artifact limit applies.
- **Fixed with X5**: the store read any `ftyp` file as `audio/mp4`, so an MP4 video put through it became an "audio" artifact. A job's
  result now goes through `put_artifact_file`; an upload keeps its path (an uploaded M4A stays audio).
- The card: `<video controls preload="metadata">` in a 16:9 or 9:16 box from `aspect`; music uses the audio player. Save and Send to
  Telegram as before; Telegram gets a video as `sendDocument` (no conversion; a refusal is the 502 of section 2.1). A file over 50 MB
  (the Bot API's cap for an upload) is neither read nor sent: 413 `not sent: Telegram takes files up to 50 MB and this video is <n> MB;
  open it on this machine: <path>` (review 1).
- The job card (`web/src/components/MediaJobCard.tsx`) under the tool call: kind, state, the time since the start, Cancel while it is open,
  the error or the refusal, Retry on `paid_not_stored`; it listens to `mediaJob` and reads `GET /api/media/jobs/:id?session=<id>`; when
  `done` it draws the artifact card. The `::job{...}` marker is read only in a result of `create_video` or `create_music` (a marker in any
  other tool's output is text), and a job is drawn only when its `sessionId` is the open conversation's (review S7).
- The file route (review S4): `X-Content-Type-Options: nosniff`, `Content-Disposition: inline; filename="<id>.<ext>"` with a name the
  daemon makes (never one from the model or the provider), `Accept-Ranges: bytes`; the file is streamed, never read into memory; a
  `Range: bytes=a-b` (or `a-`, `-n`) answers 206 with `Content-Range`, one outside the file 416 `bytes */<len>`, a range the daemon does
  not read (several, or not bytes) the whole file.
- A video's object URL in the page is held by each card that shows it and revoked when the last one unmounts (review S6), so leaving a
  conversation frees its videos.

### 9.6 Security

- The provider's answers are data: a block code, an error code and a message are shown as text, cut to 300 characters, control
  characters removed, never put into a prompt as an instruction; the notice line is fixed text plus those fields. In the line told to the
  conversation the reason is wrapped in `<untrusted-provider-text>...</untrusted-provider-text>` (a marker inside it is broken, so the block
  holds; review S8).
- The key: the header only; `reqwest::Error::without_url` on every error; a test greps the job row, the notice, the tool result, the job
  routes' answers and the error texts of a fake run for the key.
- The key goes only over `https://`, or plain `http://` to this machine: `localhost` exactly or a literal loopback address (a name under
  `.localhost` is not taken on its word, review 2). A Gemini provider row with another address cannot run a job (review 1).
- A request that could not be built (a key no header can carry) was never sent: `Unreachable` with `sent: false`, so nothing counts as
  spent (review 2). An id loses its `interactions/` prefix once, when it is kept: the poll, the cancel and the delete encode the
  kept id as it is (review 3), so a second prefix is part of the id (`interactions%2F...`).
- **Rule for every future adapter that returns a URL**: https only, a host allow-list per provider in code, each redirect hop checked
  against it and against the web guard (no loopback or private address), the key sent only to the provider's own host and never after a
  redirect, a size cap while streaming, the type sniffed from the bytes. Gemini jobs use inline results only, so none of this runs today.
- Prompts and results are the owner's data: only in the job row and the artifact, deleted with the conversation (its job rows go with it);
  the interaction at Google is deleted after a successful store, and after every other end with a remote id (review S3): `failed` and
  `refused` are deleted, `cancelled`, `timed_out` and `lost` are cancelled first and then deleted, `paid_not_stored` is kept for the owner's
  Retry and deleted when its conversation is deleted. Each call is best effort: a delete that fails (network, 5xx) is not tried again and
  the interaction stays at the provider under its own retention (Gemini: 55 days on the paid tier, 1 day on the free tier, facts file);
  nothing in the books changes.
- The job routes answer one job only to its own conversation: `GET/POST /api/media/jobs/:id...` need `?session=<id>` and answer 404 `no
  media job <id> in this conversation` when it is another one or none (review S7).
- Disk: the caps per artifact, the 200-artifact limit, 4 open jobs, `.part` and `.body` removed.

### 9.7 Prices (decision 2, from documentation, not recorded)

The `gemini` template's `mediaPrices`: `gemini-omni-1.2-flash` `{"unit": "second", "amount": "0.07", "currency": "USD"}` (720p: "an
effective price of approximately $0.07 per second"); `lyria-4` `request` `0.10`; `lyria-3.5` `request` `0.08`; `lyria-3-clip-preview`
`request` `0.04`. The owner's own price on the model (the dialog) comes first, as for images.

### 9.8 Tests

- Providers (`jobs/tests.rs`, a fake server on loopback, fixtures in `tests/fixtures/gemini-interactions/` marked "from documentation,
  not recorded"): the request body (model, input, response_format, background, store), the key only in `x-goog-api-key`, the base without
  `/openai`, each status mapped, a body over the cap refused, base64 decoded to a file, a 302 not followed, a block code read.
- Core: a video MP4 put as a video is `Video`; the same bytes expected as audio refused; an `M4A ` MP4 expected as video refused; 100 MB + 1
  refused 413; the `.part` gone after a refusal; the marker of a video.
- Daemon (`media/tests_jobs*.rs`, an injected clock and a fake adapter): submit holds the money and writes `running`; the backoff; done
  stores once; a restart (the store and the runner opened again over the same files) resumes and the hold stays held; `submitting` at the
  open becomes `lost` and spent; cancel against done (only one wins); deadline -> `timed_out` and a cancel sent; a failed store ->
  `paid_not_stored`, money counted, Retry works; a deleted conversation cancels; the limits 2 and 4; the tools' assessment, card, unattended
  refusal, no model, a refused prompt, the job marker; the routes (list, get, cancel, retry, 404, agent token 403); no key anywhere.
- Web (`scripts/test-media-web.py`): the job card running -> done -> video card, Cancel, the two default pickers with their chips; dark and
  light.

Not verified (only a real paid call can check, plan section 5): whether Omni takes `background: true`; the real step shape and that a GET
carries the video inline; a real block's shape and whether it is billed; whether a cancel is billed; a Lyria clip; a restart during a real
job; that the DELETE removes the interaction; that the MP4 plays in the KAgent window and in Brave and that Telegram takes it.
