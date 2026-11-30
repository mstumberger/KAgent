# Spec: models of every kind and their artifacts (X1 to X4)

Status: v0.0.3. Plan: `plans/multimedia-models.md` (local, not committed). Depends on: `models.md` (the model entry, the
dialog, Fetch models), `chooser.md`, `vision.md` (the image store: Artifacts reuse it and its rules),
`voice-providers.md` (the speech providers that `create_audio` and `transcribe` call), `usage.md`, `agent-loop.md` section B,
`bots.md`, `ui-performance.md`. The glossary word is **Artifact**: a file a model made, kept with the conversation and its
provenance. Out of scope: long jobs, video, music (X5), budgets and recipes (X6).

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
- No `imageModel` set: `not done: no image model is set. Next: ask the owner to pick one in Settings -> Models -> Defaults.`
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
crates/kagent-core/src/session/artifacts.rs     store, limits, delete with the session
crates/kagentd/src/api/artifacts.rs             the routes
crates/kagentd/src/media/                       the tools (create_image, create_audio, transcribe), the cell, the fetch of URLs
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
