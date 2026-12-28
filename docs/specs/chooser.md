# The model chooser

Status: v0.0.3. Plan: `plans/providers-and-quota.md` section 3 (local, not committed). One component picks a model
everywhere a model is picked: providers on the left, that provider's models on the right, a search box and filter chips.
The limits ring of each provider comes from `usage.md`.

## 1. Where it is used

| Place | File | What it picks | Rules it keeps |
|---|---|---|---|
| The composer's picker (S41) | `components/ModelMenu.tsx` | the conversation's model, then its effort | a "Default" row on top; a chosen model that is gone shows as a disabled current row with the reason; the effort slider and "Manage models" stay under the chooser |
| The widget's model sheet | `views/Overlay.tsx` (`ModelBody`) | the same | the same body; the ring only, no card |
| Settings -> Models -> Model settings | `settings/sections/models/Defaults.tsx` | `chatModel`, `fallbackModel`, `fastModel`, `visionModel` | models with role `chat` only; for `visionModel` only models whose resolved config has `supportsImage`; a "none" row (the setting's own wording); a value the list does not hold stays as the current row with its reason |
| The subagent profile form | `settings/subagents/ProfileEditor.tsx` | `model` | a "The chat model" row for the empty value; a model the providers no longer list stays selectable so it is seen |
| The task form | `views/tasks/TaskForm.tsx` | - | has no model field (a task uses the chat model); nothing to change |

Nothing the daemon refuses today becomes selectable, and nothing selectable today disappears. The one change: the vision
job offers only models that accept images (the daemon already refused the others on save).

## 2. Data

`GET /api/models` (`chat`, `fast`, `vision`, `live` lists) gives each model `{id, name, ref, providerId, providerName,
config}`. It gains `local` (the provider is local) and `free` (the model id ends in `-free`, or the provider reports a price
of 0: no provider reports one yet, so the id is the rule today). The provider rows of `GET /api/providers` gain `local`.

Since 2026-11-28 a row also has `locked` and `lockedReason` (a free model of OpenCode that has not answered this owner's key: listed
dim with "free only inside OpenCode", `aria-disabled`, and a click or Enter does nothing; `models.md` section 15) and `price`
(`{input, output}` in USD per million tokens, shown as `$1.07 / $8.50` on a row that is not free, `<$0.01` below a cent). `free` is also
true when the provider's own list says both prices are 0.

**Local** is decided by one function over the provider, `kagent_providers::is_local(provider)` (the llama.cpp switch, stage A):
- a provider of the template `llama-router` (`local-models.md` section 13) is local when it is KAgent's own router (`machine:
  "kagent"`), when the owner ticked "This is my own machine" on it (`machine: "own"`), or when its address is loopback or `localhost`;
  a router at a private address without the tick is NOT local (a LAN is not the owner's machine by itself);
- every other provider: `kagent_providers::is_local_url(base_url)`, a loopback, private or link-local IP literal, or `localhost`.
It moved out of the screen watch (which re-exports `is_local_url`) so the vision refusal, the provider view and the chooser share the one
rule. The page never decides it from an address.

## 3. The two levels

```
 Default                      Gemini 2.5 Flash      (a row above the columns, when the place has one)
 [ search: flash            ]  (Free) (Local) (Vision) (Tools) (Reasoning)
 +------------------------+-------------------------------------------+
 | Recent               5 | gemini-2.5-flash       1M  image  low high |
 | (ring) Gemini  local 12| gemini-2.5-pro         1M  image  free    |
 | NVIDIA        free   8 | ...                                       |
 +------------------------+-------------------------------------------+
```

- **Providers** (left): name, how many usable models match, the tags `local` and `free` (free: every shown model of it is
  free), the limits ring (`usage.md` section 7; none when the provider has no limit). "Recent" is the first entry when it has
  models.
- **Models** (right): the id as the owner reads it (`models/` removed), the context size (`1M`, `128k`), an image icon when
  it reads images, its reasoning levels, a "free" badge, and a check on the current one. A model that cannot be picked here
  is not listed.
- **Search** filters both levels: each space-separated term must appear in the model's name, id, provider name, or one of the
  words `free`, `local`, `image`, `vision`, `tools`, `reasoning` when the model has that. A provider whose name matches shows
  all its models. Providers with no match are hidden; the models column shows the active provider's matches.
- **Chips** (Free, Local, Vision, Tools, Reasoning) are on or off and combine with AND with each other and with the search.
- **Recent**: the last 5 models picked in any place, newest first, kept in this browser (`localStorage` key
  `kagent.chooser.recent`, a list of refs). A ref that is no longer in the list, or that the place does not offer, is left out.
  It is recorded on a pick of a model, not of "Default" or "none".
- The provider that holds the current value is active when the chooser opens (else the first).

## 4. Keyboard

The search box has the focus when the chooser opens and keeps it (`aria-activedescendant` names the cursor row), so typing
searches. Arrow Down and Up move the cursor in the active column; at the top of a column Up goes to the row above the
columns (Default or none) when there is one. Arrow Right in the providers moves to the models; Arrow Left in the models moves
back. Moving in the providers shows that provider's models at once. Enter picks the model under the cursor (in the providers
column, it moves to the models). Escape closes and returns the focus to the trigger (in a page's field, to the field). Home
and End go to the first and last row of the column. A click on a provider selects it, on a model picks it.

## 5. Files (`web/src/components/chooser/`)

`ModelChooser.tsx` (state, layout, keys), `ProviderColumn.tsx`, `ModelColumn.tsx`, `Chips.tsx`, `data.ts` (types, search,
chips, grouping, free, the context label), `recent.ts`, `ChooserField.tsx` (a trigger button that opens the chooser in a
popover, for the forms), `chooser.css`. The composer's trigger and menu stay in `ModelMenu.tsx`.

## 6. Out of scope

A workflow step's model, price classes.

## 7. Routes (v0.0.3, 2026-11-29)

Spec: `routes.md`. `GET /api/models` also carries `routes: [{ref: "route::<name>", name, job, entries: [{model, credential}]}]`. A place that
takes a model takes a route of its job: the composer's menu, the widget's sheet, Defaults (`chatModel`, `fallbackModel` and `fastModel` offer `chat`
routes, `visionModel` offers `vision` routes), the subagent profile (`chat` routes); the task form has no field.

- A route is a row of a first group **Routes** of the provider column (above "Recent"), in the models column: its name, and the entries in order as
  `model (Provider, credential) > ...` (shortened with an ellipsis, the full text in the tooltip). It has no ring, no context size and no chips of its
  own: the Vision chip is on for a `vision` route, Tools for every route, the others are off; the search finds it by its name, its models and the words
  `route` and `routes`.
- A pick saves `route::<name>` where a model ref is saved. The group is not the one that opens first for a value that is not a route, and it is not the
  default active group when the value is none.
- Files: `web/src/routes.ts` (the types, `routeRows`, `withRoutes`), `data.ts` (`ROUTES_GROUP`, the order of the groups), `ModelColumn.tsx`.
- Verified by `scripts/test-routes-web.py`.

## 8. Makes images (v0.0.3, X1; `media.md`)

`GET /api/models` has the list `image`, and every row `makes` and `accepts` (kinds). The chips gain **Makes images** (`makes-images`): on a
model whose `makes` holds `image`. It is shown only where some model of the list makes images (the image job of Defaults), so the lists of
chat models keep their five chips. Settings -> Models -> Model settings has the field **Image model** (`imageModel`): the models of the `image`
list, no route, a none row, and a current value that cannot be used stays as the row with "does not make images". The search also finds
`makes`, `images` and `picture` on such a model.

Video and music (X5, `media.md` section 9.4): `GET /api/models` has the lists `video` and `music`, read from the capabilities. The chips
**Makes video** (`makes-video`: `makes` holds `video`) and **Makes music** (`makes-music`: `makes` holds `audio` and not `text`) follow the same
rule as Makes images: shown only where some model of the list fits. Defaults has **Video model** (`videoModel`) and **Music model**
(`musicModel`) over those lists, no route, a none row; a current value that is not in the list stays as its row with "does not make video" or
"does not make music". The search finds `video` and `film`, `music` and `song` on such a model.

## 9. Decision models (v0.0.3, `decision.md`)

`GET /api/models` has the list `decision`; its rows carry `decision: true` and show the badge **Decision**. No other list holds such a model, so
a decision model is offered only where one is picked: Settings -> Models -> Model settings, field **Decision model** (`decisionModel`), over that
list, no route, a none row "(none)"; a current value that is not in the list stays as its row with "is not a decision model". There is no chip
for it (the list holds nothing else); the search finds `decision` on such a model. The provider card shows the same badge on its row, with the
usual switch: the row is not in "Not used by KAgent".

## 10. Tags (`models.md` section 14.0)

A model with `tags` shows one badge per tag, in the model column and on the row of the provider card, in the style of the **Decision** badge.
`red-team` and `uncensored` use the warning colour of the skin (`--warn`), every other tag is neutral. A tag is shown as text. In the model
column, in a narrow window, the badges go to a line of their own under the model's name; all tags are also in their tooltip. The search finds a model by a tag.
There is no chip for tags, and a tag never decides which models a list offers.
