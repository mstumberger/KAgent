# Spec: models and providers (S40)

The Models section of the settings screen has one global form for every model: a
reasoning level, an output size and a temperature in cards under the provider list,
and the roles as buttons on the rows. Nothing can be set per model, although
`providers.json` has held a per-model `config` patch since S2 and `api.md` promised
`config?` on `PUT /api/providers/:id`. "Fetch models" also marks every model it finds
as `chat` (text-to-speech, image and music models included), adds the same Gemini
model twice (`gemini-3.8-flash` and `models/gemini-3.8-flash`) and switches new models
on while the list is small. And a fallback whose provider is switched off turns "out
of quota" into "provider 'ollama' is disabled".

From S40 on the section follows ZCode's Model settings: a provider card that saves as
you leave a field, a row per model whose menu's Edit opens a per-model dialog with a
"Smart configuration" switch, and one card for what KAgent needs beyond ZCode (the
default model of each role).

## 1. Model entry (`config.md` section 4)

```json
{"id": "models/gemini-2.5-flash", "name": "", "enabled": true, "roles": ["chat"], "smart": true,
 "config": {"contextWindow": 1000000}}
```

| Field | Meaning |
|---|---|
| `id` | what the provider's API takes as `model`; unique inside the provider |
| `enabled` | on: the model can be chosen and used |
| `roles` | the jobs the model can take. `chat`: text turns, and eligible for `fastModel`, `fallbackModel` and `visionModel`. `live`: Gemini Live voice. `[]`: no job (an embedding, text-to-speech, image or music model), listed by no `/api/models` list. A model can have both |
| `smart` | `true` (the default, also for a file written before S40): `config` holds only what the owner changed and the rest comes from the built-in rules (`config.md` section 3). `false`: the editable fields come from `config` alone (section 2) |
| `config` | the personal patch (`ModelConfigPatch`) |

- The editable fields are `contextWindow`, `maxOutputTokens`, `supportsToolCall`,
  `supportsImage`, `supportsJsonSchema`, `reasoningLevels` and `reasoningPatches`. The rest of the patch
  (`enabled`, `roles`, `supportsLive`, `liveProtocol`, `requestPatch`) stays what the
  built-in rules set; the dialog does not show it.
- A row without `roles` (the first format of `config.md` section 4) is a chat model.
  An empty list is no job, where `list_models` reads it as `["chat"]` today. So the
  field loads with the default `["chat"]` when it is missing (`serde`), not `[]`.

## 2. Resolution

`kagent_providers::rules::resolve` takes one more argument, `smart: bool`.

- `smart = true`: as today. Defaults, then the built-in rules class by class, then the
  personal patch on top.
- `smart = false`: defaults, the built-in rules, then the six editable fields are reset
  to their defaults (context window 128000, max output 8192, tool calls on, images
  off, no levels, no patches), then the personal patch. The rules still decide what
  the owner cannot edit (the request patch of a site, the live protocol) and nothing
  else. This is ZCode's manual rule (`model-config.ts`, `ModelConfigRules.resolve`).

Two values are reported for a model:

- **inherited**: the resolved config with an empty personal patch and `smart = true`.
  The dialog shows it as the placeholder of each field.
- **effective**: the resolved config, what is sent today.

A manual model must hold `contextWindow`, `maxOutputTokens`, `reasoningLevels` (it may
be `[]`), `supportsToolCall` and `supportsImage` in `config`; `reasoningPatches` may be
left out (then the per-API default of `config.md` section 3 applies). The daemon
enforces this when an entry is saved (section 4), not when a file is loaded: a file
edited by hand that breaks the rule loads, and a missing field is the default.

`ProviderStore` gets `usable(model_ref) -> Option<ResolvedModel>`: the model exists, is
enabled, has role `chat` and its provider is enabled. The daemon uses it for the
chat, fast and fallback model where it only called `resolve` before.

## 3. Fetching models

`kagent_providers::discovery::merge_models`:

1. **One model, one row.** A fetched id that differs from a row's id only by a leading
   `models/` (either way round) is that row: nothing is added and the row keeps its
   id, flags and config. (Gemini's OpenAI-compatible `/models` answers
   `models/gemini-2.5-flash`; its template lists `gemini-3.8-pro`.)
2. **A job from the name.** A new row gets its roles from its id, lower case, first
   match wins:

| The id contains | `roles` |
|---|---|
| `-live`, `native-audio`, `realtime` | `["live"]` |
| `embed`, `tts`, `transcribe`, `audio`, `whisper`, `lyria`, `imagen`, `image`, `banana`, `veo`, `robotics`, `computer-use`, `deep-research`, `antigravity`, `aqa` | `[]` |
| anything else | `["chat"]` |

3. **New rows arrive disabled**, whatever the size of the list (the rule "on while
   fewer than five" is gone). The owner switches on what they want, so the picker of
   S41 never lists a music model.
4. **Rows that are wrong today.** Once, at the first load of a `providers.json` with
   `schemaVersion` below 2, a row is given the roles of the table when three things
   hold: its `config` is empty, its `roles` are `["chat"]`, and its id matches the first
   or the second row of the table. The next save writes `schemaVersion: 2`, so a role
   the owner gives such a row afterwards is never taken back at a start. The correction is idempotent;
   when it changes a row, that is logged once per provider with the number of rows
   ("gemini: 31 models are not chat models"). A row named in settings (`chatModel`,
   `fastModel`, `fallbackModel`, `visionModel`) is left alone. Nothing else moves in
   an existing `providers.json`.

Rows a template brings (`ProviderStore::add_from_template`) keep today's rule: its
chat models are on when the template lists fewer than five, its live models are
always on.

## 4. API (`api.md` section 3)

`GET /api/providers`: every model gains four fields.

```json
{"id": "models/gemini-2.5-flash", "name": "", "enabled": true, "roles": ["chat"], "smart": true,
 "config": {"contextWindow": 1000000},
 "inherited": {"contextWindow": 1000000, "maxOutputTokens": 128000, "supportsToolCall": true,
               "supportsImage": false, "reasoningLevels": ["disabled", "enabled"], "reasoningPatches": {},
               "supportsLive": false, "liveProtocol": null, "requestPatch": {}, "roles": ["chat"], "enabled": true},
 "effective": {"the same keys"}}
```

`PUT /api/providers/:id` takes the keys of today (`name`, `baseUrl`, `apiKey`,
`headers`, `enabled`) and then, in this order:

| Key | Meaning | Refused with |
|---|---|---|
| `apiType?` | one of the four API formats | 400 for another value |
| `addModels?: [{id}]` | new rows: disabled, smart, roles from section 3 | 400 when the id exists (also as a `models/` twin) or is not 1 to 200 characters without whitespace |
| `models?: [{id, enabled?, roles?, smart?, config?}]` | changes rows that exist; a key left out keeps its value; `config` replaces the patch and `roles` replaces the roles | 400 for an unknown id, a role outside `chat` and `live`, a repeated role, and what the next list says |
| `removeModels?: [id]` | deletes rows | 409 `conflict` while settings name the model in `chatModel`, `fastModel`, `fallbackModel`, `visionModel` or `liveModel` (the message says which) |
| `modelOrder?: [id]` | the order of the rows after the keys above | 400 unless it names every row exactly once |

Every check runs before anything is written: a refused request changes nothing.

Validation of `config` and `smart` (400 `invalid_input`; the message names the field):

- `contextWindow`, `maxOutputTokens`: whole numbers above 0.
- `reasoningLevels`: no blank entry, no repeat.
- `reasoningPatches`: every key is one of the effective levels and every value is a
  JSON object.
- With `smart: false`: `contextWindow`, `maxOutputTokens`, `reasoningLevels`,
  `supportsToolCall` and `supportsImage` must be in `config`.

`POST /api/providers` gains two templates, both extras of
`scripts/import-zcode-providers.py`: `custom` ("Custom (OpenAI-compatible)":
`openai-chat-completions`, no base URL, no models) and `nvidia` ("NVIDIA":
`openai-chat-completions` at `https://integrate.api.nvidia.com/v1`, three models; the
rules of its models are in `config.md` section 3). For `custom` `name` and `baseUrl`
are required (400), and it takes `apiType?` too (400 for another value), so the message
format is chosen when the provider is created.

`GET /api/models`: `chat`, `fast` and `vision` list the models with role `chat`, `live`
the models with role `live`.

`GET /api/state`: `chatModelValid` is true only when `usable(chatModel)` is some. (It
was true for any model the providers know.)

`PUT /api/settings`: a model without role `chat` cannot become `chatModel`,
`fastModel`, `fallbackModel` or `visionModel` (400); the check that a live model
cannot answer text stays. A `visionModel` also needs `supportsImage` in its resolved config
(400, the message says to switch on "Accepts images" in the model's dialog); the `settings`
tool goes through the same check.

## 5. Fallback

- A turn gets `fallback_model_ref` only when `usable(fallbackModel)` is some (the rule
  the fast model already follows in `main.rs`). An unusable fallback is none: the turn
  then fails with the model's own error ("provider error 429 ... exceeded your current
  quota"), not with "provider 'ollama' is disabled".
- The notice of a switch says why: `X is out of quota - answering with Y` when the
  error has 429 or "quota"; `X rejected the API key (Providers) - answering with Y` as
  today; otherwise `X is busy - answering with Y`.

## 6. Settings

- `options.temperature` stays, on the Model settings page. `options.reasoningLevel` is no longer
  read since S41: the effort is chosen per conversation (`picker.md`; `config.md` section 2).
- `options.maxOutputTokens` is no longer read: the model's own value is the only
  source. A value in an old file is ignored (`config.md` says so).
- `maxIterations` and `approvalTimeoutSec` move to Tools and permissions, card "Limits
  of a turn", unchanged otherwise.

## 7. The section (`web/src/settings/sections/models/`)

The pages under Models (`ui-settings.md` section 29): Providers is the list, one provider is a screen of its own,
and the defaults are on the page Model settings.

### 7.1 Provider list (`ProviderList.tsx`)

- The page Providers (`ui-settings.md` section 29): the owner's providers in their order, one row each: handle, switch, logo letter, name,
  state badge, models on, usage bar. A drag reorders them (`PUT /api/providers/order`, which exists).
- "Add provider" in the page header opens 7.2.

### 7.2 Add provider (`AddProvider.tsx`)

- The template picker stays (search, the templates, "added"). It gains "Create custom
  provider", the form of the `custom` template: name, base URL, API format (a select
  of the four, OpenAI chat completions first) and API key (optional).
- A template provider asks for its key only, as today.

### 7.3 Provider card (`ProviderCard.tsx`)

A screen of its own, `/settings/models/<provider id>` (`ui-settings.md` section 29).

- Rows: Name (an input in the title), Enabled (a toggle), API format (a `Dropdown` of
  the four), Base URL (an input; read-only with the template's address for every template
  but `custom`), API key (a password field with Show and the "Get a key" link).
- A field saves when it is left or Enter is pressed: one `PUT` per field. The key
  field is cleared after its save. A line under the card says "Saved" or "Not saved:
  reason".
- Buttons: Test connection (the result is the toast of section 17, named by the provider alone), Fetch models, Delete (a `Confirm`, as today).

### 7.4 Model rows (`ModelList.tsx`)

- Head: "Models", "n of m enabled", the filter, "Enabled only" (as today), "Add model".
- A row, left to right: the drag handle (reorders, `modelOrder`), the enabled toggle,
  the id, the badges, the buttons.
- Badges: the effective context window (`1M`, `128k`, `4096`), an image icon with the
  title "Reads images" when `effective.supportsImage`, and the roles in use (`chat`,
  `fallback`, `fast`, `vision`, `voice`), as today.
- Buttons: Test (not for a model whose only role is `live`, nor for an embedding model; it spins and is disabled while its own test runs, the
  result is the toast and the mark of section 17) and "..." (`aria-label` "More for <id>", `aria-haspopup="menu"`). "..." opens the menu of
  `components/Menu.tsx` below it, right-aligned, with **Edit** (pencil: the dialog of 7.5), **Usage** (chart: the usage of this model,
  `usage.md` section 18) and **Delete** (trash, in the colour of a destructive action, under a line: the same `Confirm` as before; a 409 is
  shown as the reason). One menu is open at a time; Escape closes it and gives the focus back to "...". "Test all" of the provider is in the
  head (section 17.4).
- The buttons "Use for chat", "Fallback" and "Use for voice" go: roles are given in
  the Model settings page.

### 7.5 The model dialog (`ModelDialog.tsx`)

Over the page with `settings/dialog.tsx` (`wide`). Title "Edit model" or "Add model".

- Header row: the "Smart configuration" toggle and its hint, "Take the built-in
  values; only what you change here is saved."
- Model ID: read-only unless the model is not in its provider's template lists.
- Context window, Max output tokens: with Smart on the placeholder is the inherited
  value and an empty field means "inherit". A field the patch holds has the accent
  border and an "override" tag. A number that was typed stays an override even when
  it equals the inherited value; clearing the field removes the override.
- "Advanced settings", collapsed (a chevron button; it opens by itself when the error
  is in one of its fields):
  - Accepts images, Supports tool calls, Answers to a JSON schema (`supportsJsonSchema`: the model takes
    `response_format` with a schema, off by default): toggles.
  - Roles: the chips `chat` and `live`.
  - Reasoning levels: an ordered list with add, remove, up and down.
  - Reasoning parameter mapping: one JSON text field (an object: a level and the body
    patch for it). With Smart on the placeholder is the inherited mapping.
- Smart switched off: the inherited values become the values of the fields, so nothing
  is lost by the switch. Switched on again: every field that equals the inherited
  value stops being an override.
- Footer: Reset (the stored values; in "Add model" it clears the form), Cancel, Save.
  Enter in a text field saves.
- Save checks as the server does (section 4), in the same order; the first error is
  shown under its field and that field gets the focus. Then one `PUT`: `addModels` for
  a new model and `models` for the change, in the same request. With Smart off the
  patch holds the six editable fields (`reasoningPatches` only when the text is not
  empty); with Smart on only the overrides.

### 7.6 Defaults (`Defaults.tsx`, replaces `Roles.tsx`)

- The page Model settings (`ui-settings.md` section 29), two `GroupCard`s: "Text" (Default chat model, Fallback, Fast, Vision, Decision model,
  Temperature) and "Pictures, video and music". The text fields that open the model chooser (`chooser.md`: providers first, search and chips) over the models with role `chat` (the list
  of the Roles card today; an empty value for none). Vision offers only models whose resolved config has `supportsImage` (v0.0.3).
- A field whose model cannot be used keeps it as the current row and shows why under it: "provider
  switched off", "model switched off" or "unknown model".
- Temperature, as today. The reasoning level left the card in S41: the effort is chosen per
  conversation in the composer (`picker.md`).
- The live model stays in the Voice section.

### 7.7 Files

```
web/src/settings/sections/models/
  ProvidersSection.tsx  the page Providers: the list, or the screen of one provider
  ProviderList.tsx    7.1
  AddProvider.tsx     7.2 (changed)
  Catalog.tsx         unchanged
  ProviderCard.tsx    7.3
  ModelList.tsx       7.4
  ModelDialog.tsx     7.5
  Defaults.tsx        7.6
  ModelSettingsSection.tsx, RoutesSection.tsx, MediaSection.tsx   the other pages (`ui-settings.md` section 29)
  useProviders.ts     the templates and providers of the pages
  shared.ts           unchanged
```

`ProviderDetail.tsx`, `Roles.tsx` and `Advanced.tsx` are deleted. Every file stays
under 300 lines. The new CSS goes into `settings.css`; `index.css` gets one rule, the
one at the end of 7.8. `Tools.tsx` gets the card of section 6.
`web/src/settings/Dropdown.tsx` is 7.8.

### 7.8 Dropdown (`web/src/settings/Dropdown.tsx`)

Every picker of this section is `Dropdown`, not a native `<select>`: the four of the
Model settings page and the API format of the provider card.
The popup of a native select is drawn by the browser, and in Brave on Linux it is a
white list, also in the dark theme; the owner rejected it on 2026-11-27 ("fix dropdown
styles": the Fallback picker, pale text on white and `gemini::models/...` as labels).

- The options are `{ value, label, hint?, disabled? }`; `label` and `hint` are React
  nodes.
- The trigger is a button (`aria-haspopup="listbox"`, `aria-expanded`) with the label
  of the current option, or the placeholder in the dim colour when the value is empty
  or unknown, and a chevron. It has the size, the border, the background and the focus
  ring of the other controls, and the width of the select it replaces.
- The list (`role="listbox"`) is a panel in the style of the composer's `.cmd-list`
  (`components/command.css`): `--glass`, the strong rim, the medium radius, that
  shadow. It opens under the trigger and above it when there is no room below; at
  least as wide as the trigger, at most 420 px; it scrolls from 280 px of height, and
  no card clips it.
- A row (`role="option"`, `aria-selected` true for the current value): the label, the
  optional dim second line, a check mark on the current value. Hover and the keyboard
  cursor are the ice colour at 12 percent. A disabled row is dim and the keyboard
  skips it.
- Mouse: the trigger toggles; a row picks and closes; a click outside closes; a
  resize or a scroll of the page closes.
- Keyboard: Enter, Space or ArrowDown on the trigger opens with the cursor on the
  current value, scrolled into view; Up, Down, Home and End move; Enter or Space
  pick; Escape and Tab close; the focus returns to the trigger. Typing letters jumps
  to the first enabled label that starts with them.
- No library and no new dependency.

A model option shows its id without a leading `models/` and the provider's name as
the dim second line, never `gemini::models/...`. An option for the current value that
is not in the list keeps its place. The reason of 7.6 ("provider switched off", "model
switched off", "unknown model") stands under the closed control and is the second
line of that row in the list.

The native selects of the other sections stay, with one rule in `index.css` next to
the `input, select, textarea` rules, so that their popups are readable in both themes
(`--glass-2` is light in the light theme):

```css
select option { background-color: var(--glass-2); color: var(--ink); }
```

## 8. ZCode references

ZCode is at `/home/virus/SystemInterface/ZCode/packages/`. Paths are under
`ui/src/settings/` unless stated. Take the pattern, not the code: KAgent has no
component library and no drag-and-drop library (a row is `draggable`, with up and down
buttons for the keyboard).

| File | Take |
|---|---|
| `model-provider-section/ProviderModelMetadataDialog.tsx` | the order of the dialog: switch, ID, context window, max output, advanced, footer (lines 128 to 376) |
| `model-provider-section/ProviderModelMetadata.ts` | `resolveProviderModelDraftCommit` (lines 108 to 325): the order of the checks, and "only what differs from the inherited value is saved" |
| `model-provider-section/ModelEditorAdvanced.tsx` | the block that is collapsed and opens on an error |
| `model-provider-section/ProviderModelReasoningLevelEditor.tsx`, `ProviderModelMetadataFields.tsx` | the ordered list of levels; the JSON field |
| `model-provider-section/ProviderFormControls.tsx` | `ModelRowInput` (line 16): what a row shows |
| `model-provider-section/SortableProviderModelList.tsx` | the row list and its ordering |
| `model-provider-section/InlineEditableProviderCard.tsx` | the card that saves on blur |
| `model-provider-section/SectionLayout.tsx`, `ProviderTemplatePicker.tsx` | the two columns; "Add provider" |
| `provider/src/config/model-config.ts` | `ModelConfigRules.resolve` (lines 387 to 423) |

## 9. Tests

- `crates/kagent-providers/src/rules.rs`: smart as today; manual resets the six fields
  and keeps `requestPatch`.
- `crates/kagent-providers/src/config.rs`: an entry without `smart` loads as `true`;
  an entry without `roles` loads as `["chat"]` and one with `[]` as no job.
- `crates/kagent-providers/src/discovery.rs`: the `models/` twin; the table of section
  3 (`models/gemini-3.8-flash-tts`, `models/gemini-3.8-live`, `models/lyria-3.5`,
  `text-embedding-3-large`, `some-chat-model`); new rows disabled at any list size;
  the correction of item 4, with the settings exception.
- `crates/kagent-providers/src/store.rs`: add, change, remove (refused while a role
  names the model), reorder; `usable`; `inherited` and `effective`.
- `crates/kagentd/src/api.rs`: every 400 and the 409 of section 4, `apiType`, the
  `custom` template without a name or without a base URL; `chatModelValid` with the
  provider off; the role check of `PUT /api/settings`.
- `crates/kagent-core/tests/agent_loop.rs` (the scripted model): a capacity error
  switches to the fallback as today; with `fallback_model_ref` empty the turn fails
  with the scripted error text; the three notices.
- `scripts/import-zcode-providers.py`: run it again over a copy taken before:
  `config/providers.builtin.json` does not change (the `custom` and `nvidia` extras and
  the two `nvidia` rules are in that file; all were added on 2026-11-27). When ZCode's
  source file has another revision than the 33 the file was generated from, keep the
  committed templates and say so in the decisions log of `IMPLEMENTATION.md`.

Scenarios: `scenarios.md` S40.

## 10. Documents of the same stage

`api.md` section 3 (the provider rows, `/api/models`, `chatModelValid`), `config.md`
section 2 (`fallbackModel`, `visionModel`, and the note on `options.maxOutputTokens`)
and section 4 (the entry fields), `ui-settings.md` section 3 (the `models` and `tools`
rows).

## 11. One API type per model (v0.0.3, 2026-11-28)

Plans: `plans/providers-and-quota.md` section 1a and `plans/copilot-provider.md` stage 2 (local, not committed). A provider
may serve models over different APIs: OpenCode answers GPT on `responses`, Claude on `messages`, Gemini on `generateContent`
and most others on `chat-completions`, all behind one key.

- `ModelEntry.apiType?`: one of the five formats (`anthropic-messages`, `openai-chat-completions`, `openai-responses`,
  `ollama-native`, `gemini-generate-content`). Absent: the provider's own. A file written before this loads unchanged
  (the field is optional and not written when absent).
- The client takes the adapter, the path and the auth of a request from the model's effective API type (`ResolvedModel::api_type()`):
  the model's, else the provider's. So do the built-in rules (`match.apiType`) and the default reasoning patch, which read the
  effective type, not the provider's.
- `PUT /api/providers/:id`, `models[]` gains `apiType`: a format, or `null` to go back to the provider's. 400 for another value;
  any of the five is accepted, and a wrong one fails at the first request with the server's own error, as a wrong provider
  format does today.
  `GET /api/providers` rows gain `apiType` (null when absent) and `effectiveApiType`.
- The model dialog (7.5) gains "API type" in the advanced block: a `Dropdown` whose first option is "Provider's default (<type>)", then the
  five formats. "Provider's default" saves `null`.

## 12. The Gemini `generateContent` adapter

`kagent_providers::adapters::gemini`, the format `gemini-generate-content`. Fixtures are written from Google's documented
formats and marked "from documentation, not recorded".

- Path: `<base>/models/<model>:streamGenerateContent?alt=sse`, the base being `https://generativelanguage.googleapis.com/v1beta`
  (a trailing `/openai` of the OpenAI-compatible base is dropped; a model id keeps or drops its `models/` prefix as given).
  For OpenCode the base is `https://opencode.ai/inference/google/v1beta`.
- Request: `systemInstruction`, `contents` (roles `user` and `model`; a tool result is a `functionResponse` part of a `user` content;
  several calls in one answer are several `functionCall` parts of one `model` content, and their results are the parts of one
  `user` content), `tools: [{functionDeclarations}]`, `generationConfig` (`maxOutputTokens`, `temperature`, `thinkingConfig` for a
  reasoning level), images as `inlineData {mimeType, data}`. Schemas are sent as they are, minus the keys Google rejects
  (`$schema`, `additionalProperties`).
- Stream: each event is a whole `GenerateContentResponse`; `candidates[0].content.parts[]`: `text` (and `thought: true` is
  reasoning), `functionCall {name, args}` (a call is complete in one event; its id is made, `call_<n>`). `usageMetadata`:
  `promptTokenCount`, `candidatesTokenCount` (plus `thoughtsTokenCount`) into `Usage`.
- Errors take the same path as every adapter: the client turns a non-success status into `provider error <status>: <body>`,
  which the loop classifies (429 or `RESOURCE_EXHAUSTED` rate limit, 401 and 403 key, 400 `INVALID_ARGUMENT` with "token count" context
  too long, a refused connection unreachable). A stream event with `error` ends the answer with that text.
- Auth: `ApiConfig.auth` (`bearer`, `x-api-key`, `x-goog-api-key`). When absent: `x-goog-api-key` for `generativelanguage.googleapis.com`,
  `x-api-key` for the Anthropic format, `bearer` for everything else (a gateway). It is a provider setting; the card shows it
  for custom providers only.
- The `gemini` template keeps `openai-chat-completions`: the owner's provider is not switched. A Gemini model may take the format
  per model (11) when the owner chooses it; it is the default only for OpenCode's Gemini models.

## 13. Embeddings

`kagent_providers::embeddings::embed(provider, model, inputs)`: `POST <base>/embeddings` `{model, input: [..]}` in the OpenAI format,
answer `data[].embedding` in the order of the inputs. For OpenCode the path is `<base>/openai/v1/embeddings`. Auth as the chat
requests. A model is an embedding model when its fetched kind is `embedding` (12). Errors as above. No batching over 64 inputs
(split by the caller). Used by memory (`memory.md` section 9); nothing else calls it yet.

## 14. Fetched model details

A fetch (3) may bring more than ids. `ModelEntry.details?` (written by the fetch, never typed):

```json
{"kind": "chat", "recommendedApi": "responses", "contextWindow": 400000, "maxOutputTokens": 128000, "image": true, "tools": true,
 "reasoning": true, "inputPrice": 1.07, "outputPrice": 8.5, "free": false, "gated": false, "freeAnswered": null}
```

`kind` is `chat`, `embedding` or another type of the provider's list (`decision`, `image`, `video`, `realtime`, `transcription`);
prices are USD per million tokens, absent when the list gives none (never guessed). The fetch updates it on every refresh and
keeps `freeAnswered`. In `smart` mode the details are a layer between the built-in rules and the owner's patch for the six editable
fields (context window, output limit, images, tools; and reasoning levels `["disabled","enabled"]` when the list says reasoning is
supported and the model's effective API is Anthropic messages or Gemini, where those two words mean something in the request: for
chat completions and responses the levels stay what the rules say, because `enabled` would be sent as an effort), so the owner's patch
still wins and the dialog's "inherited" shows them. Manual models ignore them.

A row whose `kind` is not `chat` has no roles (`[]`); an `embedding` row is listed by `GET /api/models` under `embedding`. A `decision` row
without a `recommendedApi` (one a llama.cpp server listed) has the role `decision` and is listed under `decision` (`decision.md` section 2); one
with it (OpenCode's own API for its decision models) has no role. Every other kind, and such a decision model, is listed under "not used by KAgent" in the card (14.1) and offered for no job.

### 14.0 Tags of a model

A plain list (not OpenCode's, not OpenRouter's) may give an entry `tags`, an array of strings (llama.cpp's preset line `tags = a,b`). The list
is untrusted text. Kept are at most 8 tags, each lower-cased, 1 to 24 characters of `a-z`, `0-9`, `-` and `_`; anything else (a `tags` that is
no array, a value that is no string, a longer or odd tag) is dropped, and a tag that comes twice is kept once. The row holds them as
`tags` (left out of `providers.json` when empty), and a fetch replaces them with what the list says now: a tag that is gone from the list is
gone from the row. The rows of `GET /api/providers` and `GET /api/models` carry `tags`.

**A tag changes nothing else**: not the row's kind, `details`, roles, capabilities, price or what the model may be used for. No rule may
depend on a tag; a rule that should (for example "never the Brain of unattended work") is security work with a spec of its own. A tag is
shown (a badge on the card and in the chooser, `chooser.md` section 10) and found by the chooser's search, nothing more.

Three more lists of a row, all shown only (`kagent-providers/src/tags.rs`):
- **Automatic** (`autoTags`, computed, never stored): for a model of a local provider only, from its id and its settings: `embedding`, `vision` (it
  reads images), `thinking` (it has thinking levels a server or a rule named), `code`, `uncensored`, `moe` (`a3b` in the id), the size (`35b`)
  and the quantisation (`q4_k_m`). A cloud model gets none.
- **The owner's** (`ownTags`, at most 8, 1 to 24 characters of `a-z`, `0-9`, `-`, `_`, `.`; upper case and spaces are cleaned, anything else
  is refused): set with `PUT /api/providers/:id {models: [{id, ownTags}]}`. A fetch never changes them.
- **Hidden** (`hiddenTags`): listed or automatic tags the owner does not want to see.
`tags` of the two routes is what is shown: listed, automatic, then the owner's, each once, without the hidden ones. `listedTags` is the list's.

**Edit tags** (a model's "..." menu, `TagsDialog.tsx`): two boxes, "Shown" and "Not shown", with the tags as chips. A chip is dragged between
the boxes, or moved with its button (the keyboard's way). Tags the owner uses on other models are offered in "Not shown". A new tag is typed.
Nothing is saved before Save.

### 14.1 The card

The provider card lists a row's badges as before plus its price (`$1.07 / $8.50 per 1M`, nothing when unknown), a `free` badge when
`details.free`, and, for kinds other than `chat`, `embedding` and a usable `decision`, a group "Not used by KAgent" (collapsed) that holds those rows
without a toggle. The model chooser shows `free` from the details (price 0) as well as from the id, and a model that `gated` and not
`freeAnswered` is shown dim with "free only inside OpenCode" and cannot be picked.

## 15. OpenCode as one provider

Template `opencode` ("OpenCode"): one key (`https://opencode.ai/auth`), base `https://opencode.ai/inference`, API type
`openai-chat-completions`, `api.routing: "opencode"`. The six templates `opencode-zen-*` and `opencode-go-*` and their rules are
removed from the catalog; a second template `opencode-go` ("OpenCode Go", base `https://opencode.ai/inference/go`, same routing) exists
for the owner's Go subscription. Their model rules (typed limits) go: limits come from the list.

- **Models** are fetched from `<base>/v1/models` (public; the key is sent when there is one). Each entry: `id`, `name`, `type`, `recommended_api`,
  `api` (the families it supports), `limit {context, input, output}`, `modalities.input` (an `image/...` entry means images),
  `capabilities {tools.supported, reasoning.supported}`, `cost.text {input.price, output.price}` (USD per million tokens).
- **Routing by family** (`api.routing = "opencode"`): the request path follows the model's `apiType`, set at the fetch from `recommended_api`:

| `recommended_api` | `apiType` | Path under the base |
|---|---|---|
| `chat-completions` | `openai-chat-completions` | `/openai/v1/chat/completions` |
| `responses` | `openai-responses` | `/openai/v1/responses` |
| `messages` | `anthropic-messages` | `/anthropic/v1/messages` (`max_tokens` is required: the Anthropic adapter always sends it) |
| `interactions`, `generate-content` | `gemini-generate-content` | `/google/v1beta/models/<model>:streamGenerateContent?alt=sse` |
| `embeddings` | (embedding model) | `/openai/v1/embeddings` |
| anything else (`systemone`, `images`, `videos`, `live`, `transcriptions`) | none | not used by KAgent |

  A list that names no `recommended_api` but whose `api` holds `chat-completions`, `responses`, `messages` or `generate-content` (in that
  order of preference) takes that one. `type: chat` with none of those is not used.
- **Free models.** OpenCode's documentation says its free-tier chat models answer only from within OpenCode's own client, and other
  clients get HTTP 403 even with a key. KAgent does not pose as that client: it sends no header, user agent or other
  identification of another product, ever. A model with both prices 0 is `free` and, on this provider, `gated`. A gated model is
  shown with the `free` badge and a lock that says why (in the provider card the badge "OpenCode only"), and is not selectable (`usable` is none, `unusable` says
  "free only inside OpenCode") unless its `freeAnswered` is `true`. "Test" on a gated model sends one real request with the owner's
  key: 200 sets `freeAnswered: true` (remembered for that model, so it becomes selectable); 403 sets `false` and the result says
  "free only inside OpenCode (HTTP 403)"; the key is never blamed. At a turn, a 403 of a gated model is reported the same way
  (the text does not say "API key"). Any other status does not change `freeAnswered`.
  A model that was unlocked by an earlier test and later answers 403 is locked again: the client sets `freeAnswered: false` at the 403, in a
  test and at a turn alike, so it is not selectable and the lists show "free only inside OpenCode" at once. A turn on it fails with that
  text, and the fallback model takes the rest of the turn as for a provider that cannot answer (section 5), without compacting first.
- Models arrive disabled, as in 3. Chat models with a known `recommended_api` get role `chat`; embedding models get none and are listed
  as embedding models (14).

### 15.1 Migration (`providers.json` schema version 3)

At the first load of a file with `schemaVersion` below 3 (the file is first copied to `providers.json.v2.bak`, mode 0600, unless the
copy exists; the v2 migration made no copy, this one does):

1. The providers made from `opencode-zen-chat`, `-messages`, `-responses` become ONE provider `opencode` when every one of them that has
   a key has the same key (the key moves to the new provider; a provider without a key does not count). They keep their models: a
   row is merged into the new provider's rows with the `apiType` of its old provider, enabled and config kept. Providers with
   different keys are left as they are (and reported in the log).
2. The `opencode-go-*` providers become one provider `opencode-go` ("OpenCode Go", base `https://opencode.ai/inference/go`) by the same rule.
3. A model reference `<oldId>::<model>` in `chatModel`, `fastModel`, `fallbackModel`, `visionModel`, a subagent profile's `model` and a task's
   `model` is rewritten to `opencode::<model>` (or `opencode-go::<model>`). A reference whose model has no row in the new provider
   after the merge is kept as it is and named in the log ("opencode migration: kept chatModel x::y, no such model"). Nothing is deleted.
4. The order list gets the new provider where the first old one was.
5. `schemaVersion` becomes 3 at the next save. The migration is a function of the file and returns the map of old to new
   provider ids, which the daemon applies to the settings and the tasks (a file the daemon cannot write is reported, not hidden).

## 16. OpenRouter

OpenRouter's own list, `GET https://openrouter.ai/api/v1/models` (public), gives each model `context_length`, `architecture.input_modalities`
and `output_modalities`, `pricing.prompt` and `pricing.completion` (USD per token, as strings), `top_provider.max_completion_tokens`,
`supported_parameters` (`tools`, `reasoning`) and `endpoints` (the paths the model answers on). The fetch fills the details (14) from it:
prices in USD per million tokens; `free` when both prices are 0 (the ids end in `:free`); `kind: chat` when the model answers on a chat
path (`/api/v1/chat/completions`, `/api/v1/messages` or `/api/v1/responses`) and its output is text; `kind: other` otherwise (a
batch-only model, an image or video generator). Fixtures are recorded 2026-11-28 (a trimmed list).

The existing template uses `anthropic-messages` at `https://openrouter.ai/api`, which reaches `https://openrouter.ai/api/v1/messages`, a path
the list names for every chat model. It stays. The paths of each API type at OpenRouter: `openai-chat-completions`
`/api/v1/chat/completions`, `anthropic-messages` `/api/v1/messages`, `openai-responses` `/api/v1/responses` (documented as beta). The
template gets `auth: "bearer"` (its documentation uses a bearer token for the Anthropic-style path too); a provider added before keeps
what it had (`x-api-key`, no `auth`). OpenRouter's free models are not gated.

Its key: `GET https://openrouter.ai/api/v1/key` (with the key) answers `data {label, limit, limit_remaining, usage, is_free_tier, ...}`
(USD). It becomes a Limit with unit `usd`, source `provider` (`usage.md` section 10).

## 17. The result of testing a model (v0.0.3, 2026-11-29)

The result is shown the way ZCode shows it (its `ProviderFormControls.tsx` and `ModelConnectivityResult`), with two additions of KAgent's.

### 17.1 The answer

`POST /api/providers/:id/test` (`api.md`) answers `{ok, latencyMs, reply?, unlocked?, error?: {code, message}}`.

- `code` is the category, decided by the daemon from the failure (the page never parses text): `auth` (401, an API key refused, 403 that is not
  the free-model refusal), `model_not_found` (404, "model not found", the provider has no such model), `rate_limit` (429, quota, rate limit,
  out of credit, 402), `network` (a refused or reset connection, DNS, a timeout, the 30 s limit of the test), `server` (5xx but 503),
  `no_endpoint` (the provider has no base URL; no request is made), `provider_unavailable` (the provider is switched off),
  `model_unavailable` (503 or "overloaded", and a free OpenCode model that is refused, section 15) and `unknown` for anything else. The order
  is the one written: the HTTP status the failure names decides before its words.
- `message` is the provider's own words (the text after `provider error 401 Unauthorized:`), or the whole failure when it has no such form;
  at most 300 characters; the key never appears (it never did).
- The old string `error` is gone: its only readers were the Test buttons of this page, which now read `error.message`. Nothing else in the
  tree (the widget, the scripts) reads it.
- A failed test still sets the card's `lastError` as before, except the free-model refusal, which is a lock and not an error of the provider.

### 17.2 The toast

One toast per provider and model, key `model-test:<providerId>:<modelId>` (a test of the provider alone: `model-test:<providerId>`), that
changes state in place (`notices.md` section 4). The name in it is `<provider name> / <model id>`, or the provider's name alone.

| State | Text (ZCode's, word for word) | Lifetime |
|---|---|---|
| pending | `Testing <provider> / <model>` with a spinner | until the answer; no timeout; closable |
| success | `<provider> / <model> connected`; a second, smaller line `<ms> ms, "<first words of the reply>"` (KAgent's addition), and "It answered: it can be used now." when the test unlocked a free model | 6 s; closable |
| failure | `Failed to connect <provider> / <model>: <reason>` | 8 s; closable |

`<reason>` is the label of the code: `auth` "Authentication failed", `model_not_found` "Model not found", `rate_limit` "Rate limited",
`network` "Network error", `server` "Server error", `no_endpoint` "No endpoint configured", `provider_unavailable` "This provider is
currently unavailable", `model_unavailable` "This model is currently unavailable", `unknown` "Test failed"; followed by `: <message>` when the
message adds something (it is not the label again, and not empty), cut to 200 characters. A second test of the same model replaces the
toast; tests of other models stand beside it. The model's Test button shows a spinner and is disabled while its own test runs; the other
models stay testable. A request that does not answer in the page (the connection to the daemon fails) is a failure with `network`.

### 17.3 The row

After a test the model's row has a mark until the page is left (the next reload of the window): a green dot with the title `<ms> ms, "<reply>"`
or a red one with the reason as its title. It is kept in the page, not saved. A second test replaces it.

### 17.4 Test all

A button in the head of the model list, for the enabled chat models of the provider (not the live-only, not the embedding rows). It
says how many requests it will make before it starts ("Test all makes 7 requests with your key. Go on?", a `Confirm`). The models are tested
one after another, never in parallel (free tiers limit requests per minute); each has its own toast and mark; "Stop" ends it after the
request that is running (that one finishes and shows its result). At the end one summary toast, key `model-test:<providerId>:all`:
"<provider>: 7 connected, 2 failed" (and ", 1 not tested" after a stop), kind error when any failed, else info.

### 17.5 Tests

Daemon: each code from fixtures of each API family (401, a missing model, 429, 5xx, 503, a refused connection, a timeout, a missing base URL,
a switched-off provider, the free-model refusal). Web (`scripts/test-providers-web.py`, dark and light): pending then success and then
failure with each reason, the 8 s timeout, the key (the same model replaces, another adds), the spinner and the disabled button, the mark, Test
all with a failing model in the middle and Stop.

## 18. Routes and named credentials (v0.0.3, 2026-11-29)

Spec: `routes.md`. Two additions to the model references of this document:

- A model setting may hold **`route::<name>`** (`chatModel`, `fallbackModel`, `fastModel`, `visionModel`, a conversation's choice, a
  profile's `model`; not `liveModel`). `resolve` and `usable` answer for the first entry that is usable now; the loop walks the
  entries over the turn (`routes.md` section 3). Section 5 (the fallback) still holds for a plain `fallbackModel`: it is read as the
  second entry of a route of two. Its notice names the credential when an entry has one.
- A provider has **named credentials** (`routes.md` section 4): `providers.json` has `credentials`, a provider row has `credentials: [{name,
  hasKey}]`, a concrete ref may be `<providerId>#<name>::<modelId>`, and `ProviderStore::resolve` then uses that key. The provider's
  own `apiKey` stays its default. Deleting a provider deletes its credentials.
- `kagent_providers::split_ref` is unchanged; `split_account("gemini#work") = ("gemini", Some("work"))`. A provider id never contains
  `#` or `::`.

## 19. Capabilities and the image job (v0.0.3, X1; `media.md`)

A model entry gains two fields and a model's details three: `capabilities` (what the owner set about what it takes and makes, every key
optional: `input`, `output`, `tools`, `reasoning`), `rolesPinned` (the owner set `chat` and `live` by hand), and in `details` the
`inputs` and `outputs` the provider's list says (OpenCode `modalities`, OpenRouter `architecture`) and `imagePrice` (USD per image). The
effective capabilities are the owner's, else the list's, else the id's rules (`kagent_providers::capabilities::rules_by_id`), else text to
text; `config.supportsImage` adds `image` to the inputs.

- **Roles are derived.** `roles` stays stored, and is rewritten from the capabilities when they change (a Fetch, the dialog): `chat` is text
  in and text out (for a row of a list: a chat model of that list, unless the owner set the outputs), `live` is a live voice model by its id,
  `image` is `image` among the outputs. A `roles` change through the API pins `chat` and `live` (`rolesPinned`); `image` always follows
  the outputs. The role `image` cannot be set by hand.
- **Migration** (`providers.json` schema version 4): at the load, a row whose stored `chat` and `live` differ from the derived ones is pinned
  as it was, so no model changes its jobs; the only new role is `image` for a model that makes images (test: a stored file of schema 3).
- `GET /api/providers`: every model also has `capabilities`, `effectiveCapabilities`, `inheritedCapabilities` (with nothing the owner set)
  and `capabilitiesFrom: {input, output}` (`owner`, `list` or `rules`), `rolesPinned`. `PUT /api/providers/:id`: a model change takes
  `capabilities` (replaces the override; `{}` clears it; a kind outside `text`, `image`, `audio`, `video` or another key is 400).
- `GET /api/models` has the list `image` (role `image`, enabled, provider enabled) and every row `makes`, `accepts`, `imagePrice`.
- `imageModel` (a setting like `visionModel`): a model with the role `image` that makes images, else 400; not a route; protected from the
  `settings` tool (the owner picks where prompts go). Deleting its provider clears it; it is one of the models that cannot be removed.
- The model dialog shows "Accepts" and "Makes" as one switch per kind, with "from the provider's list" where the list said it. The
  "image" switch of Accepts is the "Accepts images" switch of Advanced. A save sends `capabilities` only when a switch changed (as the
  difference from `inheritedCapabilities`) and `roles` only when the owner changed the chips.
