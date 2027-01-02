# Spec: recommended local models (S47) and the model library (M1 to M3)

Milestone: `docs/milestones/v0.0.2.md` section 0, item 8. Terms: `GLOSSARY.md`
(Recommended model). Depends on: `models.md` (providers, roles, Fetch models),
`platform.md` (hardware probes).

A Settings page "Local models": what this machine can run, what KAgent recommends for
each job, and a Download button. The models run in Ollama; KAgent installs nothing but
models, and only when the owner clicks or confirms. Sections 8 to 14 extend the page into a
library (several cards, a folder of the owner's, files from the Hugging Face Hub, a runtime
of his choice); sections 1 to 7 stay as built.

## 1. The machine (`GET /api/local-models`)

```json
{"ollama": {"reachable": true, "version": "0.9.1", "baseUrl": "http://127.0.0.1:11434"},
 "gpu": {"name": "NVIDIA GeForce RTX 3060", "vramTotalMb": 12288, "vramFreeMb": 10366,
         "source": "nvidia-smi"},
 "ramTotalMb": 64000,
 "installed": [{"id": "qwen2.5:7b-instruct", "sizeMb": 4683, "jobs": ["chat"]}],
 "recommended": [ ...section 2, each with "fit" and "installed"... ],
 "pulls": [{"id": "gemma3:4b", "state": "pulling", "doneMb": 812, "totalMb": 3300}]}
```

- GPU through `kagent_core::platform`: `nvidia-smi --query-gpu=name,memory.total,
  memory.used --format=csv,noheader,nounits`; AMD from
  `/sys/class/drm/card*/device/mem_info_vram_total`; none: `gpu: null` and the fit is
  judged against RAM (CPU inference, marked "slow"). Several GPUs: the largest.
- `installed` from Ollama `GET /api/tags`. Ollama not reachable: the page shows how to
  start it and nothing else; KAgent does not install Ollama.

## 2. The list (`config/local-models.json`, shipped, read-only)

Hand-kept, updated with releases; `{"schemaVersion": 1, "models": [...]}`:

```json
{"id": "gemma3:4b", "name": "Gemma 3 4B", "jobs": ["vision", "chat"],
 "sizeMb": 3300, "vramMb": 4500, "context": 8192, "tools": false,
 "languages": ["en", "sl"], "note": "Reads screenshots; light enough to sit next to the desktop.",
 "engine": "ollama"}
```

- `jobs`: `chat`, `vision`, `embedding`, `stt`. `vramMb`: what it needs loaded at its
  default quantisation with `context`. `tools`: whether it calls tools reliably (a chat
  model without it is not offered as the Brain, only as a helper).
- First content (sizes are checked against Ollama's library when the stage is built,
  and a model that does not exist there is left out, never guessed):
  - chat: `qwen2.5:7b-instruct` (tools), `qwen2.5:14b-instruct` (tools), `llama3.1:8b`
    (tools), `gemma3:12b` (no tools; Slovenian).
  - vision: `gemma3:4b`, `gemma3:12b`, `qwen2.5vl:7b`, `llama3.2-vision:11b`.
  - embedding: `nomic-embed-text`, `bge-m3` (multilingual).
  - stt: Whisper `large-v3-turbo` and `small` (`engine: "whisper"`): listed, marked
    "KAgent cannot use a local speech model yet (planned)", no Download in v0.0.2.
- Fit, per entry, from the GPU of section 1 (pure function, tested):
  - `fits`: `vramMb` <= 85 % of `vramTotalMb`.
  - `tight`: up to 100 % ("fits when nothing else uses the card").
  - `too big`: above; with `gpu: null`, `slow` when `vramMb` <= 50 % of RAM, else
    `too big`.
  - A second line when `vramMb` > `vramFreeMb` now: "<n> MB are in use by other
    programs at the moment".
- One entry per job is marked "Recommended": the largest that `fits`, preferring
  `tools` for chat and the owner's language (`persona.language`) when it is listed.

## 3. Downloading

**No new model goes into Ollama's store** (models-folder.md section 12, the owner's rule "no model outside the models folder, no
duplication"; a two-way door: `pull::NEW_INTO_OLLAMA` is `false`). `POST /api/local-models/pull` for a model Ollama does not have yet is
409 with the sentence `pull::OLLAMA_STORE` ("Ollama keeps its own store outside the models folder, so KAgent no longer downloads models
into it or copies files into it: add models to the models folder instead (Install from the Hub on this page)."), and nothing is queued;
the page shows that sentence instead of Download. A model Ollama ALREADY has keeps working as before: listed, used, "Add to Models"
(the same route only adds the provider's row: no byte is downloaded), Remove. The text below describes the code that stays for the door.

- `POST /api/local-models/pull {id}`: only an id of the shipped list (anything else is
  400: this is not a general model installer). Starts Ollama `POST /api/pull` (stream)
  and answers 202; progress goes out as `localModelsChanged {pulls}` (at most twice a
  second) and is in `GET /api/local-models`.
- Before it starts: free disk at Ollama's model folder must be `sizeMb` + 2 GB (else
  409 with the numbers); at most one pull at a time, others queue.
- `DELETE /api/local-models/pull/:id` cancels (Ollama keeps the partial layers; a later
  pull resumes). A failed pull keeps its error on the row with Retry.
- Done: the daemon runs Fetch models on the Ollama provider (`models.md` section 3) so
  the model appears there, switched on, with the roles of its `jobs` (`vision` and
  `chat` map to role `chat` with `supportsImage` for vision; `embedding` has no role).
  It is not made the Brain or anything else by itself; the row offers "Use for
  vision" / "Use as fallback" / "Use as Brain" (a `PUT /api/settings`, the role check of
  `models.md` applies).
- `DELETE /api/local-models/:id` removes an installed model of the list (Ollama `DELETE
  /api/delete`), refused with 409 while a setting names it.
- No Ollama provider yet: the first pull adds it from its template (`models.md`).

## 4. The page (Settings -> Models -> Local models and its neighbours; `ui-settings.md` section 30)

The cards below stand on five pages (Local models, llama.cpp, Ollama, Download models, Text from images). The groups per job are one list, "Recommended", on Download models.

1. Machine card: the GPU and a VRAM bar (used by others, free), RAM, Ollama's state and
   version. No GPU: "No graphics card found: models run on the processor and are slow."
2. One group per job (Chat, Vision, Embedding, Speech to text), each a list of rows:
   name, the id in mono, size, the fit chip (`fits` green, `tight` amber, `too big`
   grey, `slow` amber), the note, and one of: Download (disabled with the reason when
   `too big`), a progress bar with Cancel, or "Installed" with its "Use for ..." button
   and Remove. The recommended row carries the "Recommended" badge and sits first.
3. Installed models that are not on the list: a plain list at the bottom, no buttons
   ("managed in Settings -> Models").

## 5. For the agent

Tool `local_models` (group `agent`, RO): `{}` gives the machine and the list with fit,
so "which local model should I use for vision?" has an answer. It does not pull: the
answer names the page, or the model asks the owner and the owner clicks. (A pull by
voice is not in v0.0.2.)

## 6. Files

```
config/local-models.json
crates/kagent-core/src/platform/gpu.rs       the probes, parsers with real samples
crates/kagentd/src/local_models/mod.rs       state, fit, recommend (pure parts tested)
crates/kagentd/src/local_models/pull.rs      the Ollama stream, queue, cancel, disk check
crates/kagentd/src/local_models/http.rs      the routes
crates/kagentd/src/local_models/tool.rs
web/src/settings/sections/LocalModels.tsx, web/src/settings/local-models/*
```

## 7. Tests (no network: a fake Ollama on loopback)

- `gpu`: the parsers on recorded `nvidia-smi` output (one card, two cards, the "N/A"
  of a card without memory reporting) and the sysfs files; no GPU.
- Fit and recommend: the table of section 2 for 12 GB, 8 GB, 4 GB and no GPU; the
  language preference; a chat model without tools is never the recommended Brain.
- The shipped file parses; every id is unique; `deny_unknown_fields`.
- Pull: an id outside the list is 400; progress events; the disk check; one at a time;
  cancel; a failed stream; Fetch models after success gives the roles; remove is 409
  while a setting names the model.
- Web, headless with a mocked API: each fit chip, a running pull, Cancel, "Use for
  vision", the no-GPU and the no-Ollama states, dark and light.
- With the owner: download `gemma3:4b` (the model of screen watch) and set it for vision.

---

# The model library (M1 to M3)

Plan: `plans/model-library.md` (local). Everything in sections 8 to 14 is the owner's click:
no tool downloads, registers, starts or deletes a model, and the `settings` tool cannot change
`models.dir` (a protected key). The shipped list of section 2 stays neutral and unchanged.

## 8. The machine with several cards (M1)

- `kagent_core::platform::gpu::probe_all()` returns every card: `nvidia-smi` prints one line per
  card (`name, memory.total, memory.used`), the amdgpu sysfs files one folder per card; the two
  lists are joined (NVIDIA first). A card without memory reporting is skipped. `probe()` stays
  as "the largest". The probe runs at every `GET /api/local-models`, so a card plugged in or
  removed shows at the next look (no restart). `MemAvailable` of `/proc/meminfo` gives the free RAM.
- `GET /api/local-models` gains `gpus: [Gpu]` (every card, in order), `vramSumMb`, `ramFreeMb`,
  `modelsDir` (section 9), `runtimes` (section 13); `gpu` stays the largest card. Each entry of
  `recommended` gains `placement` (below).
- **Placement**, three ways a model can fit, a pure function `placement::place(need_mb, cards,
  ram_free_mb, offload_ok)` (tested as a table):
  - `oneCard`: `need <= largest card - 1024 MB` (the overhead of context and buffers).
  - `allCards`: two or more cards, `need <= sum of cards - 1024 MB per card`; the model is split
    across cards by layers; speed is bounded by the slowest card.
  - `offload`: `need` is more than the cards hold; the cards take what they can (the sum minus the
    overhead per card, at least one card), the rest goes to system RAM, which must be at most
    free RAM minus 4096 MB. Offered only for a model marked sparse (mixture of experts: the GGUF
    header has an expert count, or the owner's list says so) or when the owner asks ("let me
    offload any model", a switch on the page, off by default). The note says what it costs: "about
    N GB stay in RAM; slower, mainly for models with few active parameters".
  - `tooBig`, or with no card `cpu` (`need <= 50 % of RAM`) as in section 2.
  - `need` of a file is `size + 10 %` (context and buffers); of a list entry its `vramMb`.
- The Machine card shows each card with its bar, then "All cards: N GB" and the RAM.

## 9. The folder of models, and files from disk (M1)

- Setting `models.dir` (`settings.models.dir`, string; empty means `~/models`; absolute or `~/...`;
  a protected key, changed on the screen only). The page shows it with the free space of its disk
  (`df -Pk`, as section 3) and a field to change it. It is THE models folder: nothing is loaded or
  written outside it, and a configured folder is never created (only the default `~/models`, at the
  first download): `models-folder.md` (the checks, the pin and its four states, the guard `admit`).
  Add from disk accepts only a path inside it (`models-folder.md` section 3). The page changes it on the **Models folder** card, not in the
  Library (`models-folder.md` section 9); files of the old layout are listed there as not loaded until the Move brings them in.
- Layout: `<dir>/<author>/<repo>/<file>`. Every part is checked: no `..`, no `/` inside a part, no
  leading dot, nothing but the characters of a Hub name; a file name that fails is refused before any
  byte is written.
- `GET /api/local-models/library`: every `.gguf` under `models.dir` (three levels) and every path
  the owner added from disk, each with `path`, `sizeMb`, `source` (`downloaded` or `disk`), the
  header (below), its placement and its runtime state (sections 12 and 13).
- **Add from disk**: `POST /api/local-models/library/add {path}`: a GGUF file, or a folder
  (searched to depth 3). The path is kept in `<data>/models/library.json` (the file is not copied or
  moved); `DELETE /api/local-models/library/add {path}` forgets it without touching the file.
- **GGUF header** (`gguf.rs`, pure, reads at most the first 8 MB): magic `GGUF`, version 2 or 3,
  the key/value table. KAgent reads `general.architecture`, `general.name`, `general.size_label`,
  `general.file_type` (the quantisation name), `<arch>.context_length`, `<arch>.block_count`,
  `<arch>.expert_count` and `general.parameter_count` when present, and the tokenizer's
  `chat_template` only as "has one". A truncated, wrong or non-GGUF file gives `header: null` and
  `headerError` in words, never an error of the whole list. Strings longer than 64 KB and arrays are skipped.
- Roles guessed from the header: `vision` when a sibling `mmproj` file exists or the architecture
  ends in `vl`/`vision`; `embedding` when the architecture is `bert`/`nomic-bert`; else `chat`. The owner
  corrects them in Settings -> Models after registering (section 12).

## 10. The Hub (M2)

- **Hosts** (`hub/hosts.rs`, an `Egress` placed before the web guard): `https` only, and a host
  that is `huggingface.co`, `hf.co` or a subdomain of either. The API and the repository pages are
  `huggingface.co`; `GET /<repo>/resolve/<rev>/<file>` answers a redirect to a file host: the Xet
  bridge (`cas-bridge.xethub.hf.co`) or the older `cdn-lfs*.huggingface.co` / `cdn-lfs*.hf.co`. These
  are the hosts the Hub itself redirects to; any other host in a redirect is refused and the download
  fails with the host's name. Redirects are followed by hand, at most 5 hops, each hop through the
  web guard (`web.md` section 1: public addresses only). The owner's token is sent to
  `huggingface.co` only, never to a file host.
- **Search**: `GET /api/local-models/hub/search?q=&sort=downloads|recent&cursor=` asks
  `https://huggingface.co/api/models?search=<q>&filter=gguf&sort=downloads|createdAt&direction=-1&limit=20`.
  A pasted link (`https://huggingface.co/<author>/<repo>[/...]`) or `author/repo` is a direct look
  (section below). The answer: `items: [{id, author, downloads, likes, createdAt, license, gated, tags}]`
  and `next` (the Hub's `Link: rel="next"` cursor, opaque). Answers are capped at 1 MB and parsed
  tolerantly (an item without an id is skipped).
- **A repository** (`GET /api/local-models/hub/repo?id=author/repo`) asks
  `/api/models/<id>?blobs=true` and gives: `id`, `author`, `license` (`id`, `warning`), `gated`
  (`false`, `auto`, `manual`), `baseModel`, `tags`, `downloads`, `likes`, `lastModified`, `parameters`
  and `contextLength` from the `gguf` block, `card` (text, below) and `files`.
  - **Files**: every `.gguf` of the repository (folders included) except `mmproj` and `imatrix`
    files, which are listed apart as "companion files". Each row: `file`, `sizeMb`, `quantisation`
    (read from the name: `Q4_K_M`, `IQ3_XXS`, `BF16` ...; "unknown" otherwise), `sha256` (the LFS
    hash the Hub gives), `placement` (section 8), `parts` (a split set `-00001-of-00004` counts as
    one row with `parts: 4`, the sum as its size; since stage B it downloads as all of its shards, section 13B.3, and carries `shards`:
    each shard's `file`, `sizeBytes` and `sha256`). One row is
    `recommended` for this machine: the largest file that fits one card, else all cards, whose
    quantisation is not a full-precision one (`F16`, `BF16`, `F32`); none: no row is recommended.
  - **Licence**: `cardData.license`, else the `license:` tag. `warning` is set when it is unknown
    or `other`, when its id contains `nc` as a word (`cc-by-nc-4.0`, `*-nc`), or when the repository is
    gated: "non-commercial", "licence not stated" or "gated: needs a token and an accepted licence".
  - **The card** is the repository's README, fetched with `GET /<id>/resolve/main/README.md` (at most
    256 KB, `text/*` only), front matter removed. It is **data**: shown as plain text in a `<pre>`
    style box (no HTML, no Markdown rendering, no image loaded), its links are shown as text and
    open only on a click, in the browser, with `rel="noopener noreferrer"`; it is never put in
    a model's prompt and no tool returns it. A test pins that it reaches no tool output.
- **Token** for gated repositories: `PUT /api/local-models/hub/token {token}`, `DELETE`, and
  `GET` -> `{set: bool}`. Stored through `TokenStore` (the Secret Service, the 0600 file
  `hf.secret` under `KAGENT_HOME`), never returned, never logged, never in an error message.
  A gated repository without a token answers 401/403: the dialog says "needs a token" (`gated:
  true, tokenSet: false`) and offers the field; the download refuses with the same words.
- Every Hub request is a `GET`, carries `User-Agent: KAgent/<version>` and nothing of the
  owner's, and goes through `web::Transport` (`web.md` section 1): timeouts, no cookie, the egress.

## 11. Downloads (M1, M2)

- A download of a model file is refused with the sentence of `models-folder.md` section 2 when the models folder is not `ready`; a queued
  row waits for it; the file goes only where `ModelsRoot::destination` allows (`models-folder.md` section 3).
- A row may carry a `url` instead of a Hub file: the OCR helper and language data (`ocr.md` section 10.3) come down through the same machinery (resume, free-space check, SHA-256 before the file is put in place, pause, cancel, the list) from `github.com` and `githubusercontent.com` over https only, with no token. `download_url.rs` starts them; the finished row calls the hook the OCR module set.

- `POST /api/local-models/downloads {repo, file}` is the **only** way a download starts: it is an
  owner's click (the route needs the daemon token like every route; no tool and no `settings` key
  reaches it, and a test pins that the registry and the settings tool contain nothing that starts
  one). The answer is 202 with the row, or 409/400 with the reason.
- **Before the first byte**: the repository and file are looked up again (`blobs=true`) for the
  exact size and SHA-256; the free space of `models.dir`'s disk must be at least `size + 10 %`
  (else 409 with both numbers, nothing is created); a gated repository without a token is 409.
- **Transfer**: `GET https://huggingface.co/<repo>/resolve/main/<file>` through the hosts rule of
  section 10 into `<file>.part`; after an interruption the next request carries `Range: bytes=<n>-`
  (the server must answer 206 with a matching `Content-Range`; a 200 restarts from zero; a 416 with
  a full `.part` goes to the check). A stalled stream (60 s without a byte) is an interruption.
  The SHA-256 of the whole file is computed at the end, reading the `.part` once (also after a resume).
  Equal to the Hub's value: the file is renamed into place. Different: the file is **deleted** and
  the row says "the file did not match its checksum and was deleted". A file the Hub gives no hash
  for is refused ("no checksum to verify").
- **States**: `queued`, `downloading`, `paused`, `verifying`, `failed`, and the finished row leaves
  the list (the file is in the library). At most 2 are `downloading`; the rest are `queued`.
  `POST .../downloads/:id/pause` stops the transfer and keeps the `.part`; `.../resume` queues it
  again; `DELETE .../downloads/:id` cancels and deletes the `.part`. The state is kept in
  `<data>/models/downloads.json` after every change (`downloading` and `queued` rows read at start
  become `paused`: **a daemon restart never starts a download by itself**; the owner presses Resume).
- Progress is `modelDownloadsChanged {downloads}` (at most twice a second, protocol event) and
  `GET /api/local-models/downloads`; the end is a notice ("<file> is downloaded and checked" or
  the failure), with a button to the library.
- A file is deleted from the library with `DELETE /api/local-models/library/file {path, sizeMb}`:
  `sizeMb` must equal the size the page showed (the confirmation names it), else 409; a model
  registered with Ollama is unregistered first (section 12); a file the owner added from disk is
  not deleted by this route (only forgotten): 400 says so.

## 12. The owner's list (M2) and registering a model (M3)

- `<config>/models/picks.json` (`config.md` section 19): `{schemaVersion: 1, picks: [{repo, file,
  note, sizeMb, license, sparse, addedAt}]}`; routes `GET`, `POST {repo, file?, note?}`, `PUT {repo, note}` and
  `DELETE {repo}` on `/api/local-models/picks`, and `POST /api/local-models/picks/seed`. A pick is keyed by its
  repository and holds `files: [{file, sizeMb, label}]` (the file kept when it was added, or the ones the
  suggestions were sized for: `12 GB`, `24 GB`); adding looks the repository up on the Hub and refuses a
  name that is not there. **Add to my list** on a search hit or the dialog;
  Remove; the note is edited in place. A row shows size and placement; the speed says
  "speed: not measured yet" until section 14. It is a list of the owner's, empty on a new
  install; the button "Add the verified suggestions" fills it from `config/model-picks.seed.json`
  (the entries the verification step found on the Hub on 2026-11-29: `IMPLEMENTATION.md` section E
  has the table, and the entries it did not find). Rows of the owner's list are checked again only when the
  owner opens their dialog (nothing is fetched in the background).
- The note of the plan about models with their refusals removed is shown once on the page, as
  written: "KAgent's own permission rules, approvals and spoken confirmation do not depend on the
  model and stay as they are; what such a model will write is the owner's responsibility." (a
  dismissible card; the dismissal is kept in the browser only).
- **Ollama** (`register.rs`): **Register is refused** (409, the sentence `pull::OLLAMA_STORE`; fix round M3): Ollama copies the file into
  its own store, a second copy outside the models folder. The page shows the button disabled with the sentence; Unregister of a model
  registered before stays. The training's fallback without `llama-server` (13C.5) gets the same refusal. What follows is the code that
  stays for the two-way door (`pull::NEW_INTO_OLLAMA`). A downloaded or added GGUF is registered with `POST
  /api/local-models/library/ollama {path, name?}`. The daemon writes a Modelfile
  (`<data>/models/modelfiles/<name>.Modelfile`: `FROM <absolute path>`, a `PARAMETER num_ctx` only when the
  header gives a context length and it is at most 32768, no template: Ollama reads the file's own) and
  asks Ollama to create the model with `POST /api/create {model, modelfile, stream: true}` through the
  existing Ollama client (`ollama.rs`), so Ollama links to the file where its version reads a path and
  does not copy it twice. An Ollama version that no longer takes a Modelfile over the API answers
  with an error: the row then shows it and the exact command for the owner, `ollama create <name> -f
  <Modelfile path>`, which KAgent does not run. The name is `kagent/<the file's name without .gguf>`,
  lower-cased, anything but a-z 0-9 . _ - made into a hyphen (a `kagent/` namespace, so these are told apart from
  pulled models; the file name already carries the repository's quantisation). Which file has which name is kept in
  `<data>/models/registered.json`. The model arrives as a row of the Ollama
  provider through the `arrive` rule of a pull, with the roles of the header (section 9) and
  `context_window` from it; tool calling stays unknown. `DELETE /api/local-models/library/ollama {path}`
  unregisters (`DELETE /api/delete`) and drops the row, 409 while a setting names it; the file stays.
  No Ollama running: the page says so and nothing else happens.

## 13. The llama.cpp router: KAgent's local runtime (v0.0.3, stage A)

Plan: `plans/llama-cpp-switch.md` (local), stage A. Facts: `plans/facts-llama-server.md` (the documentation of build b13435) and
`plans/facts-llama-router-observed.md` (the router as observed on the owner's machine). KAgent runs ONE `llama-server` in router mode
(started without a model, with a presets file: one section per model) as its own child, and is its client. It stands next to Ollama:
nothing of Ollama is removed or migrated in this stage. It replaces the single server of M3 that the owner started per file (its routes
`POST/DELETE /api/local-models/library/serve` and the provider `llama.cpp (KAgent)` are gone; a provider row of that name an older
version made stays as the owner's and is not touched).

### 13.1 Found and probed

- **Order** (13E.2): KAgent's own build of `<data>/llama/installed.json` first, then PATH. The page says which one is used (`source`).
- Looked up at every start, view and Load in the absolute entries of PATH (a relative entry is skipped), resolved through its links to
  its real absolute path, which is the one run (`router_binary.rs`). It is accepted only when the real file, **every folder above it up to
  `/`**, and every folder above the PATH entry it was found in (a link's own folder) belong to the owner or to root and can be written
  neither by other users nor by a group, except the owner's own private group: the daemon user's primary group when `/etc/group` lists no
  member of it but that user and no other user of `/etc/passwd` has it as primary group (a pure function over the two texts). A sticky
  world-writable folder such as `/tmp` is refused like any other. Otherwise the page shows the path and the refusal, which names the exact
  path, who can write it and the command: "<path> is not used: <folder> can be written by its group (gid 50); run: chmod g-w '<folder>'"
  (or "by other users; run: chmod o-w", or both: "chmod go-w"; or "belongs to another user (uid N)"), and no router starts.
- **The wrapper**: under systemd the router is started through `systemd-run --user --scope`. `systemd-run` comes through the same trusted
  lookup; when none is found, or the one found is refused, the router starts without its own scope (what it already did when
  `systemd-run` is not installed) and the refusal is logged. No program on the start path is found through `xdg::which`.
- Not installed: `runtimes.llamaServer` says "llama.cpp's
  llama-server is not installed. Press Set up llama.cpp in Settings -> Models -> llama.cpp, or install it from your distribution or build it from
  github.com/ggml-org/llama.cpp, then press Refresh. KAgent installs nothing of the system.", no router starts, a request to the provider `local` fails with that sentence, and nothing else changes.
- Every option is **probed** against `llama-server --help` of the installed binary (`llama_args::probe`): the first of its documented
  names that the help shows is the one used. Router options: `--models-preset`, `--host`, `--port`, `--api-key-file` are required (without
  one the router is not started and the page says which); `--models-memory-margin`, `--sleep-idle-seconds`, `--cache-disk`, `--no-webui`,
  `--offline` are wanted (left out with what that costs). Per-model options (13.2): a key the help does not show is not written, and the page says
  "this llama-server has no --<name>: <what that costs>".
- `runtimes.llamaServer` of `GET /api/local-models`: `{installed, path, options, missing, hint, router}` (`router` is 13.7's state).
- `installed` says one thing only: KAgent has a program it can start itself. Whether llama.cpp is **available** on the machine is 13.1a.

### 13.1a When llama.cpp counts as available (`runtime/yours.rs`)

A llama-server the owner runs (a systemd user service, a terminal) counts, also when its program is outside PATH and is not KAgent's build.
`runtimes.llamaServer.available` is true when one of these holds, checked in this order:

1. KAgent has a program of its own to start (`installed`: its build, or PATH, accepted by the rule of 13.1).
2. A llama-server that is not KAgent's runs and listens on a TCP port (13F.3: read from `/proc`; the unit from its cgroup).

`runtimes.llamaServer.yours` is the owner's own server, or null: `{state, unit, scope, url, router, wantsKey, provider, text}`.

- `state`: `running` (a process with a port), `noPort` (a process, but no listening port of it is seen: it is starting, or belongs to another
  user), `stopped` (a unit file starts a llama-server and no process runs from it). With several, the first that listens is shown, one in
  router mode before one with a single model; then one without a port; then a stopped unit.
- `url`: `http://<address>:<port>/v1`, from the socket it listens on, never from its arguments: `127.0.0.1` for a socket on every IPv4
  address, `[::1]` for one on every IPv6 address, else the address of the socket.
- `router`: it was started without a model argument (`-m`, `--model`, `-mu`, `--model-url`, `-hf`, `-hfr`, `--hf-repo`, `-dr`, `--docker-repo`).
- `wantsKey`: its arguments carry `--api-key` or `--api-key-file`. Only the NAME of the argument is looked at; its value is never kept,
  shown or logged.
- `provider`: `{id, name, enabled}` of the owner's provider whose base URL has that address (any name of this machine counts as the same)
  and port, or null.
- `text`: what is so and what the owner can do, in one or two sentences. A stopped unit gets its start command as text (`systemctl --user
  start <unit>`, `sudo systemctl start <unit>` for a system unit); KAgent never runs it.

Nothing is sent to that server to find this out: "available" means it runs and listens, not that it answered. KAgent uses it only as a
provider (13.8). While `provider` is null and the server runs, the machine card offers **Use this server**: the owner's click adds the
provider (`POST /api/providers`: template `llama-router`, or `custom` for a server with one model, with `url`) and reads its model list
(`fetch-models`), the first request it ever gets. With `wantsKey` there is no button: the text says to add it in Settings, Models, with its key.

The page says "Running (your own server)" for `running`. When KAgent has no program of its own, `hint` says why: with an own server, that
KAgent runs no second one and that only the library's Load needs KAgent's build; with none, which places were looked at (KAgent's build, PATH,
running processes, unit files) and what to do. `installed`, `router` and the setup plan keep their meaning: they are about KAgent's own router.

### 13.2 The presets file (`llama_args.rs`, a pure writer)

- `<data>/models/presets.ini`, mode 0600, written atomically from the library (section 9) and the machine's cards (13.3) before every
  router start. The format is the documented INI (facts 1): `version = 1`, then one section per model. Keys are the long option names
  without their dashes (the name the probe found), one `key = value` per line, a blank line between sections, the file ends with a newline.
- **Which files**: every `.gguf` of the library whose header reads, except projector (`mmproj`) files and the shards after the first of a
  split model (`-00002-of-00004.gguf` and on: the router loads the rest itself from the first). A path (or a value) with a line break,
  `[`, `]`, `;`, `#`, `"`, `'`, `\`, or a space at its start or end is left out, and the page lists it as "<path> cannot be offered: its
  path has <a semicolon, a hash sign, a quote, a backslash, ...>": an INI parser could read the rest of the line as a comment, a quoted
  string, an escape or a line continuation, or trimmed text. A path that is not UTF-8 is left out too ("bytes that are not UTF-8"): it
  would be written changed and name no file.
- **Section name = the model id** the requests use: the file name without `.gguf` and without a shard suffix `-00001-of-0000N`,
  lower-cased, every character other than `a-z 0-9 . _ -` made a hyphen. **Stable**: the id a file is given is kept in
  `<data>/models/preset-ids.json` (id to path, 0600) and stays with that file. A new file whose name is taken by another file gets the
  name and 6 hex characters of the SHA-256 of its path (`qwen-3fa91c`, more characters if even that is taken), never a number by the
  order found; new files are named in sorted order. An id whose file is gone is "not in the library" and no other file answers to it,
  with one exception: a plain id (no hash) comes back to a new file of the same name, the file moved or downloaded again. An id with a
  hash belongs to its path only. A `preset-ids.json` that cannot be read is never reset in silence: it is kept as
  `preset-ids.json.damaged`, the owner gets one notice, and the ids are made again from the paths alone (a name one file has is its id,
  a name several files share gets the hash of each path), so a plain id is never guessed onto another file. The ids `x-2`, `x-3` of the
  first build of this stage were never on master and no install has them: nothing maps them.
- **Keys, in this order** (only those with a value): `model` (the absolute path), `device`, `split-mode`, `tensor-split`, `n-gpu-layers`,
  `n-cpu-moe`, `fit`, `ctx-size`, `cache-type-k`, `cache-type-v`, `parallel`, `threads`, `flash-attn`, `override-tensor`, `load-mode`,
  `lazy-mode`, `batch-size`, `ubatch-size`, `reasoning`, `spec-type`, `spec-draft-n-max`, `jinja`. Values of a model's row: what the fit of section 8 computes
  (`n-gpu-layers` 99 when every layer fits, else the count; `n-cpu-moe` for a sparse model with part in RAM; the cards of 13.3, and
  `fit = off` whenever KAgent wrote the cards), `ctx-size` = the header's context length up to 65536 (8192 when the header has none),
  `parallel = 1`, `jinja = true` when the header has a chat template. The other keys (KV types, threads, flash attention, tensor
  overrides, load and lazy mode, reasoning, speculation) come from the model's own defaults, which stage B's catalog fills; in this
  stage no file has any, and the writer is tested with the measured Qwen4 section byte for byte:

  ```ini
  [qwen4-35b-a3b-ud-iq4_xs]
  model = /m/unsloth/Qwen4-35B-A3B-GGUF/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf
  device = Vulkan1,Vulkan0
  split-mode = layer
  tensor-split = 52,48
  n-gpu-layers = 99
  fit = off
  ctx-size = 65536
  cache-type-k = q4_0
  cache-type-v = q4_0
  parallel = 1
  threads = 16
  flash-attn = on
  override-tensor = per_layer_token_embd=CPU
  load-mode = none
  lazy-mode = off
  jinja = true
  ```
- The file never carries a key, a host or a port (the router controls those, facts 1).

### 13.3 The cards: Vulkan's names, nvidia-smi's memory

- The router's device names (`Vulkan0`, `CUDA1`, ...) are read from `llama-server --list-devices` (10 s limit). Its output format is
  NOT documented (facts 6 says only "prints devices and exits"): a line `<Name>: <description> (<total> MiB, <free> MiB free)` is read,
  anything else is skipped. This format was an assumption; a CUDA build printed it on this machine (recorded, plan 1.2 step 5:
  `CUDA0: NVIDIA GeForce RTX 3060 (11909 MiB, 11673 MiB free)`). The Vulkan format stays in "not verified".
- Vulkan numbers the cards in the opposite order to `nvidia-smi` on the owner's machine (measured): the order is never assumed. A device
  is matched to a card of section 8 by its name: a description that is exactly the card's name first, then one that names it followed by
  no other word (`NVIDIA RTX A2000 (Ampere)` names `NVIDIA RTX A2000`; `RTX 3060 Ti` never names `RTX 3060`), and among cards of the same
  name by rank of free memory (the most free with the most free). A device that matches no card is not used.
- One card (`oneCard`): `device = <the card with the most free memory>`. Several (`allCards`, `offload`): `device` lists the matched cards
  with the most free memory first, `split-mode = layer`, `tensor-split` = each card's share of the free memory in whole percent (the
  shares add up to 100). With nothing matched, no `device`, `split-mode` or `tensor-split` is written, `fit` is left to the server, and
  the page says "the cards could not be matched to llama-server's devices: it places the model itself".
- Pure functions (`router_cards.rs`), tested with the swapped order seen on the owner's machine (two RTX 3060, Vulkan0 = nvidia card 1).

### 13.4 The process (`router.rs`)

- **When**: at the first request to the provider `local` (13.5), or when the daemon starts if `settings.models.routerAtStart` is on
  (default off; a protected key like the whole `models` section). A Load on the page (13.7) starts it too. Nothing starts it otherwise.
- **Command line** (the probed names): `--models-preset <data>/models/presets.ini --host 127.0.0.1 --port <a free port> --api-key-file
  <data>/models/router.key --models-memory-margin 500 --sleep-idle-seconds <models.idleMinutes x 60; at most 60 on battery> --cache-disk
  <data>/prompt-cache --no-webui --offline` (`--offline` only when the help shows it). Never a key, never an address other than loopback.
  No model comes from anywhere but the presets: the router's cache variables point at an empty folder of KAgent's and an id that is
  not a preset is refused by the daemon (`models-folder.md` section 3, "The llama.cpp router finds nothing but the presets"). `models.idleMinutes` is read when the router
  starts: a change takes effect at its next start (a restart for changed presets, a crash, the daemon's next start), not at once.
- **The key file** `<data>/models/router.key`: 32 random bytes as hex, one line, made new at **every start** with mode 0600 (the old
  file is removed first and never reused, so no wider mode is ever carried over). The key is never on a command line, in a log line, an event, an answer
  of the API or an error message; the client reads it from the daemon when it sends (13.5).
- **The prompt cache** `<data>/prompt-cache/` (the router refuses to start when the folder is missing, so it is made first). Its size
  is capped by the footprint sweep (`footprint.md` section 7.2, `footprint.promptCacheMaxMb`, default 4096).
- In its own systemd scope and process group with the allow-listed environment (`coders::env`, as M3 did) without `XDG_CACHE_HOME`
  and with `LLAMA_CACHE`, `HF_HUB_CACHE`, `HF_HOME` = `<data>/models/router-no-cache` (empty, 0700, checked at every start), stderr kept (the last 8000
  characters) for the failure's words. Ready when `GET /health` answers 200 (it does at once with nothing loaded; up to 30 s); `/health`
  never says that a model is ready (13.6). **The port is the child's**: the port is chosen free, closed and then bound by the child, so
  another program could take it in between; after `/health`, the listening socket of 127.0.0.1:<port> (its inode in `/proc/net/tcp`)
  must be held by the child or one of its descendants (`/proc/<pid>/fd`). When that cannot be proven the router is stopped and failed
  ("another program answers on port <n>"), and no request with the key is sent. A run record `<data>/models/router.json` `{pid, port}`;
  at the next daemon start a recorded pid is stopped (TERM, up to 40 s, then KILL) only when it is exactly KAgent's router: its argv[0]
  ends in `llama-server` and its arguments carry `--models-preset <this data folder>/models/presets.ini` (the same file under another
  spelling, through a link or with a doubled slash, is the same file: both sides are resolved). Anything else (a reused pid,
  the owner's own llama-server) is left alone; the record is removed either way. M3's `servers.json` is removed and nothing is stopped.
- **A daemon crash**: the router runs in its own scope with no parent-death signal (no unsafe code and no new dependency for one), so it
  can outlive a crashed daemon, holding its memory, until the next daemon start stops it by the check above.
- **Presets changed** (a file added, forgotten, deleted or downloaded; the cards changed): the file is written again and the router is
  restarted only when no request to it is in flight; otherwise the restart waits for the last one to end. A request that arrives while a
  restart is pending is served by the running router. The restart checks again once it holds the start lock: a request that began while
  it waited makes it wait for the last request too. In flight are the conversation's requests (13.5) and the daemon's own: a Load and
  a speed measurement (section 14), each one flight (a request that asks again ends its flight before it takes the next).
- **The bound**: a waiting restart cannot starve. 120 s after it was asked for, new requests wait at the gate (they are not counted in
  flight) while the ones in flight finish; then the router restarts and the waiting requests go on. A request waits at the gate at most
  300 s, then ends with "the local router is restarting for changed models and did not finish within 300 s; try again".
- **A waiting restart ends** when the router starts with the new presets anyway (a crash restart) and when the router is stopped: a
  stopped router never starts again by itself, and the models are not loaded again for nothing.
- **Ended**: the moment the process is reaped its address is no longer handed out, before its last stderr words are read (a model
  process that inherited stderr can hold the pipe open for up to the 2 s the words are waited for).
- **Crash** (the process ends and KAgent did not stop it): restarted after 2 s, 10 s, then 30 s; at most 3 restarts in 10 minutes, then
  it stays `failed` with the last line of its stderr ("llama-server ended 4 times in 10 minutes: <line>"), the page shows it, and the next
  request or Load tries again from the start.
- **Shutdown** (daemon stop, and before a restart): TERM to the process group, wait up to 40 s (a router waits for a load in progress,
  31 s observed), then KILL; the run record is removed.
- Idle: the router stays up; its models sleep after the idle time (`--sleep-idle-seconds`) and free the cards' memory; the first request
  after that wakes the model (about 30 s observed).

### 13.5 The provider `local`

- Made by the daemon at the first router start (never by a template the owner picks): id `local` (or `local-2` ... when the owner has a
  provider of that id), name "Local (llama.cpp)", template `llama-router`, API `openai-chat-completions`, `machine: "kagent"`, base URL
  the placeholder `http://127.0.0.1:0/v1` (it cannot be dialled; a live port is **never saved**, and a file that holds one from an older
  build is read as the placeholder), **no key stored** in `providers.json` or the keyring.
- Its model rows are the preset ids, with the roles of the header (section 9) and `context_window` = the written `ctx-size`; a new
  preset adds a row (on), a row whose file left the library is switched off, not deleted (a setting may name it). It is not made the Brain
  or anything else by itself.
- `machine: "kagent"` is set by the daemon only: a provider patch or an add that sends it is refused (400). A patch that changes its
  `baseUrl`, `apiKey` or `headers` is refused too (400, "<field>: KAgent's own router gets its address and key from the daemon at every
  request"): such a value would be shown and never used. The same value again is no change.
- **Before every request** to a model of it, the caller asks the store (`ProviderStore::reach` for a resolved model,
  `ProviderStore::reach_provider` for the provider's own calls such as Refresh), which asks the daemon (`kagent_providers::router::
  LocalRouter`, set on the store): the router is started when it is not running and the answer is its base URL and key, which are used for
  that request only. The request is counted as in flight until it ends (13.4's restart waits for it). Every caller that turns a model or a
  provider into an address goes through it: the conversation client, embeddings, screen watch's local and cloud vision, the `screen` tool's
  vision, `create_image`, the markets reader and the provider's Refresh. A test walks every file built into both crates (followed from each crate's root through its `mod` declarations; a module under
  `#[cfg(test)]` is left out, never a file by its name), function by function: a function that reads a provider's address or key, or
  calls a helper that returns or dials one (`api_base`, `models_url`, `embeddings_url`, `router::root_of`, `Auth::of`, `model_status`,
  `watch_loading`, ...), reaches itself, or is on a list with its reason (a whole file that never dials KAgent's router, or one function
  given a model its caller reached). One function that reaches does not clear the rest of its file. A new caller that skips it fails.
- **Fail closed**: a request to KAgent's router that was not reached (it still has no key) is refused before anything is sent, with
  "KAgent's local router was not reached for this request" (the embeddings, the model list and the conversation client check it).

### 13.6 Client behaviour for a router (`kagent-providers/src/router.rs`)

For every provider of template `llama-router` (KAgent's own and one at another address, 13.8):
- **Waiting for a load is normal**: a request for a model that is not loaded blocks until it is (25 to 40 s observed, 69 s once). The wait
  for the start of an answer is never shorter than 180 s (a loopback router keeps the request's own 600 s).
- **"loading <model>"**: while a request waits for its first byte, `GET <root>/models` (with the key) is read every 2 s; when the model's
  `status.value` is not `loaded`, the turn shows the status line "loading <model>" once. Reading stops when the answer starts; `/models` is
  exempt from the idle count (facts 8), so this never keeps a model awake. `/slots` is never read (it does).
- **One retry**: a 500 whose message has `proxy error` or `failed to load` is sent once more after 4 s (a dead model process is noticed by
  the router a few seconds late, observed), whatever time has gone by; the status line says "the local model was not ready: asking again".
  Before the retry KAgent's router is reached again (13.5): when it crashed and was started again, the retry goes to its new address with
  its new key. A second failure is the error. The same holds for the general resend after a 429 or 5xx: KAgent's router is reached
  again (the old flight ends first) before every resend, so a resend never goes to an address nobody proved.
- **Unknown model**: only the router's own answer, a 400 whose message is `model '<id>' not found`, ends the request with "<model> is not
  in the library of <provider> (HTTP 400)", never retried. Any other 404 says "<provider>: the address answered 404: <message>" (another
  program on that address, a wrong path), never "not in the library".
- Other answers follow the general rules (429 and other 5xx retried within 30 s).

A **decision model** of a router (llama.cpp's listing says it puts out `decisions`) is recognised when the provider's models are fetched: it
never chats, shows the badge "Decision", and is picked in Settings -> Models, row "Decision model" (`decision.md`).

A preset of a llama.cpp router may carry a line `tags = red-team,uncensored` (the option `--tags`, informational to the router). Its list gives
them as `tags` of the model's entry, and a fetch of the provider's models shows them as badges (`models.md` section 14.0). They are display and
search only. KAgent's own presets file (13.2) writes no tags.

### 13.7 The page and the routes

- `GET /api/local-models/router`: `{state: "notInstalled" | "stopped" | "starting" | "running" | "failed", port, error, restarts,
  skipped: [string], models: [{id, path, status, failed, exitCode}]}`; `models` comes from the router's `GET /models` while it runs (status
  `loaded`, `sleeping`, `loading`, `unloaded`, and `failed` when an unloaded row says `failed: true`), else from the presets with status
  `unloaded`. Reading it never starts the router and never wakes a model. When the binary is refused (13.1) or gone while a router
  started earlier still runs, `state` stays that router's and `error` carries the refusal; with nothing running it is `failed`
  (`notInstalled` when gone).
- `POST /api/local-models/router/load {model}`: starts the router when needed, then `POST /models/load`; 202. 404 for an id that is not
  a preset of the running router (checked after it started, before the request leaves). `POST /api/local-models/router/unload {model}`: `POST /models/unload?wait=1`; 204; 409 when the router is not running or the
  model is not loaded. Both are the owner's clicks: no tool and no route of `/api/agent/*` reaches them.
- A file of the running router's list that is gone from the disk, deleted by any program, is noticed when a page reads the router or the
  library (`notice_gone_files`): the presets are written again as after a delete in the Library, its row in Settings, Models is switched
  off and never deleted (13.5). No watch runs; a folder that is not ready has its own rule (`models-folder.md` section 2).
- The library row (section 9) shows the router status of its preset (`router: {id, status, failed, exitCode}`), and Load or Unload; a
  `loading` row is read again every 2 s while the page is open. The Machine card shows the router's state, port and failure. The measured
  speed (section 14) comes from the `timings` of the router's answer.
- The page no longer depends on Ollama being reachable: the machine, the library, the router and the Hub are shown either way; only the
  groups of the shipped list (which pull through Ollama) say that Ollama is not running.

### 13.7a The owner's controls of the router

The card "Router service" of the page llama.cpp (`RouterControls.tsx`, `router_control.rs`). Owner's clicks only: no tool and no route of
`/api/agent/*` reaches them.

- `POST /api/local-models/router/start`: 204 once it runs; 409 with the reason.
- `POST /api/local-models/router/stop {force?}`: 204 once it ended and every model's memory is free. 409 when it does not run, or while a
  request is in flight without `force`; the page asks first and sends `force`. The next request to a local model starts it again.
- `POST /api/local-models/router/restart`: 200 `{waiting}`: it waits for the last request in flight (13.5); one that does not run is started.
- `POST /api/local-models/router/free`: 200 `{unloaded: [id], failed: [{id, why}]}`: every loaded or sleeping model is unloaded, the router
  stays. 409 when it does not run or a request is in flight.
- The card also holds `models.idleMinutes` (it counts from the router's next start) and `models.routerAtStart`.

### 13.8 A router at another address

- Template `llama-router` "llama.cpp router" in Add provider: the owner types the base URL (`http://<host>:<port>/v1`) and the key.
  Fetch models lists its models (`GET <base>/models`, the OpenAI list the router answers with every preset). The client behaviour of
  13.6 applies; KAgent writes no presets and starts nothing for it.
- **Local** for pricing and the local-only features is decided by the provider's kind (`chooser.md` section 2): a router at another
  address is local only when the owner ticks "This is my own machine" on that provider (`machine: "own"`), whatever its address. The
  tick is for that host: a change of the base URL to another host clears it (another port of the same host keeps it), unless the same
  change ticks it again.

### 13.9 Not verified: the owner's checks with a real llama-server

Everything above is tested against fakes. These need the real binary, and stay here until the owner has looked:
- Whether the router passes its key to the per-model processes on their command line (`ps -eo args | grep llama-server` while a model
  is loaded). If it does, the key is visible to every local user while a model runs.
- Whether llama-server writes the key to stderr. Unknown, so KAgent does not rely on it: the last stderr line shown on the page and in
  errors has the key's value replaced and goes through the secret redaction (`kagent_core::secrets::scrub`); a test makes a fake binary
  print its key and checks that no error and no page shows it.
- How the presets INI parser treats `;`, `#` and quotes in a value (KAgent refuses them, 13.2, so the answer only decides whether that
  refusal is wider than needed).
- The real output of `llama-server --list-devices` of a Vulkan build (13.3's format is recorded for CUDA only).
- Deleting prompt-cache files under a running router (the footprint sweep does it, `footprint.md` section 7.2).
- A self-built llama-server in a folder the owner's umask made group-writable (0775) is refused (13.1); `chmod g-w` on the folder and the
  file is the fix the page's reason points to.

## 13B. Models without Ollama (v0.0.3, stage B)

Plan: `plans/llama-cpp-switch.md` (local), stage B. Facts: `plans/llama-cpp-measurements.md` (the measured flags and files) and the two facts
files of section 13. The shipped list of section 2 gains entries that run in the router of section 13: downloaded from the Hub through the
downloader of section 11, found by the library scan of section 9, given their measured flags in the presets of 13.2, and removed by KAgent.
Ollama entries stay and work as before. Nothing of Ollama is removed or migrated (stages D and E); embeddings through the router are **not
built yet: they wait for a measurement** with a real embedding model next to a chat model in one router (plan stage B, the router facts do
not say whether one router serves both).

### 13B.1 The entries (`config/local-models.json`, `engine: "llama"`)

```json
{"id": "unsloth/Qwen4-35B-A3B-GGUF/UD-IQ4_XS/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf",
 "name": "Qwen4 35B-A3B (UD-IQ4_XS)", "jobs": ["chat"], "sizeMb": 30553, "vramMb": 20400, "context": 65536,
 "tools": true, "languages": ["en"], "note": "...", "engine": "llama", "needs": "2 x 12 GB",
 "flags": {"cache-type-k": "q4_0", "cache-type-v": "q4_0", "threads": 16, "flash-attn": "on",
           "override-tensor": "per_layer_token_embd=CPU", "load-mode": "none", "lazy-mode": "off"}}
```

- **The id is the Hub repository and the file**: the first two parts are the repository (`author/name`), the rest is the file's path in it
  (a folder of the repository included). A split model is named by its FIRST shard (`-00001-of-0000N`).
- `needs`: what the machine must have, in words, shown on the row ("2 x 12 GB"); `vramMb` is what the placement of section 8 judges.
- `flags`: the model's measured defaults, the keys of 13.2 that the fit does not compute (`cache-type-k`, `cache-type-v`, `threads`,
  `flash-attn`, `override-tensor`, `load-mode`, `lazy-mode`, `batch-size`, `ubatch-size`, `reasoning`, `spec-type`, `spec-draft-n-max`), named as the preset keys.
  `batch-size` and `ubatch-size` are whole numbers from 1 to 65536 (the entry fails the check otherwise); like every key they are written
  only when the installed `llama-server --help` shows the option (`-b`, `-ub`), and named once on the page when it does not.
  `deny_unknown_fields`: another key fails the file. The cards (`device`, `split-mode`, `tensor-split`, `fit`) are never in the catalog:
  they are the machine's (13.3), because Vulkan's order differs per machine (measured). An entry has `flags` (every build) and an optional
  `cudaFlags` (the same keys), added over `flags` ONLY when the build that runs is CUDA: KAgent's own build by its recorded backend
  (`cuda-12.8`, `cuda-13.5`), any other program by the devices its `--list-devices` names (`CUDA0`); `Entry::flags_for(cuda)`. On Vulkan and
  CPU the preset has exactly the flags the entry had before the setup branch (`git show a36d73ed:config/local-models.json`). Both sets are
  checked as data. **Where MTP is on, and why:** Qwen4's `cudaFlags` carry the measurement of 2026-12-21 (`plans/plan-llama-local-setup.md`
  1.2 step 6, taken on the owner's two RTX 3060 in an OpenCode session): `batch-size 2048`, `ubatch-size 256`, `spec-type draft-mtp`,
  `spec-draft-n-max 2`; CUDA 85.3 tokens per second against Vulkan 67.5 (short generation, +26 percent), long generation 86.8 against 66.2,
  long prompt 1608 against 1133, the same acceptance of the draft on both, 65 against 56 without MTP. **Where it stays off:** every
  Vulkan and CPU build, because the older Vulkan record (`plans/llama-cpp-measurements.md` A4 and A5) shows MTP gave +16 percent on a long
  prompt and 0 on a short one, its peak came within 60 MiB of the guard on card 1 at ctx 131072, it ran out of memory with `--parallel 2`
  and did not help with two streams; so a Vulkan build keeps the speed it had, not an unmeasured one. The measured command's split comes
  from 13.3, not from the entry. The presets file is KAgent's own, written whole at every router start from the library, the machine and
  this list (13.2): it holds no setting of the owner's that a merge of defaults could overwrite (the owner's own server has its own
  files, never touched), so a change of the catalog follows at the next start for everyone, which is why the CUDA flags are gated by the
  build and not by a migration.
- `context`: the preset's `ctx-size` for this model; 65536 for Qwen4 (plan default: speed does not change with it, 131072 leaves the desktop's
  card at 11.0 to 11.5 GB).
- First content, from the measurements only (nothing guessed):
  - Qwen4 35B-A3B UD-IQ4_XS, two shards (20,516,282,464 and 11,520,258,240 bytes, measured), needs 2 x 12 GB, the flags above (the measured
    winning command without the cards; MTP and the batch sizes only in a CUDA build), context 65536, first in the list of llama entries.
  - Qwen3.8 27B UD-IQ2_XS (one file, 7,625,883,648 bytes), needs 1 x 12 GB, `cache-type-k`/`cache-type-v` `q8_0`, `threads` 16, `flash-attn`
    `on`, context 32768 (the largest measured on one card; 65536 was not measured for it).
  - The repository and file paths are read from the folder layout of the measurement (`<author>/<repo>/[<folder>/]<file>`, the files'
    size and SHA-256 matched the Hub's API then). **Not verified** against the Hub by this stage: a path that is wrong fails at Install
    with "<repo> has no file <file>", before any byte is written.
- **The entries are data** (security): at load every llama entry is checked and one that fails is left out of the list with a log line (a
  test pins that the shipped file has none that fails): the repository passes `valid_repo_id` (section 10), every part of the file's path
  passes `safe_part` and `dest_path` (section 9), the file ends in `.gguf` and is not a later shard, `needs` is at most 40 characters of
  letters, digits, spaces, `x` and `.`, every flag value is at most 64 characters of `A-Z a-z 0-9 _ = , . -`, and `context` is 1 to 262144.
  The presets writer of 13.2 still refuses a value with a hostile character on its own (the check is not relied on alone). An Ollama entry
  that carries `needs` or `flags` fails the same way.
- A llama entry is never "Recommended" (section 2's rule is for Ollama's pulls) and is never pulled: `POST /api/local-models/pull` with its
  id is 400 "<name> is installed with Install on the Download models page (from the Hub), not through Ollama".

### 13B.2 Installed

- **Installed** = every file of the entry is found by the library scan (section 9) at its place under `models.dir`:
  `dest_path(models.dir, repo, file)` for a single file, and for a split model the same folder with each shard's name
  (`-0000k-of-0000N`, k = 1..N). Nothing is asked of Ollama or of the router. A model with some shards only is "incomplete" (the row says
  how many of N are there) and is not installed.
- The router's presets (13.2) give a file of the library that is the first file of a llama entry the entry's `flags` (as the model's
  defaults) and its `context` as `ctx-size`; the fit still computes the layers and the cards. Only the exact path under `models.dir`
  matches: a file of the same name elsewhere (added from disk) keeps the header's defaults.
- A split model whose later shards are not all in the library gets no section, with the note "<path> is not in the presets: <k> of <N>
  parts are there" (the router would fail to load it). This holds for every split file, not only catalog entries.
- `GET /api/local-models`: each llama row of `recommended` carries `engine: "llama"`, `repo`, `file`, `files` (the repository paths of every
  shard, or the one file), `parts` (N or null), `needs`, `have` (how many files are found), `installed`, `paths` (the files under
  `models.dir`), `preset` (the router's id of its first file when it has one) and `placement` (section 8, from `vramMb`). `downloadable` is
  true for a llama entry (it is installable), `fit` and `recommendedFor` stay as section 2 computes them (never recommended).

### 13B.3 Download: a split model is all of its shards, a shard on disk is linked

- The link's destination and every candidate go through the guard of `models-folder.md` section 3 (and section 7 for files of other programs).
- **Install** is `POST /api/local-models/downloads {repo, file}` of section 11, the owner's click, unchanged for a single file. A file of the
  Hub that is a split set (`parts: N`) is now downloadable: the start looks the repository up again (`blobs=true`) and takes the set's shards
  from that answer, each with its own size and SHA-256 (`shards` on the row of section 10). Refused before anything is written: a shard
  without a hash ("the Hub publishes no checksum for <shard>"), a shard without a size, a set whose shards are not all listed ("<file> is a
  set of N parts and the Hub lists <k>"), a gated repository without a token, and too little disk for the shards that must come down (their
  sum and 10 %).
- **Each shard is one row** of the downloads (its own id, `dest`, size and hash, resume, pause, cancel, the check before the rename), in
  shard order. A shard already at its place is skipped when the lookup below knows it with the same hash and size; one there that KAgent did
  not download and check is refused ("<path> is already there and KAgent did not download it: delete it or use Add from disk"). A start
  when every shard is in place is 409 "already in the library". A shard already in the downloads list is 409 as before, and the list is
  looked at again when the rows are added: two quick starts of the same file or shard never queue it twice (the second is 409).
- **The lookup** (`<data>/models/shards.json`, 0600, written atomically): every file the downloader checked (its SHA-256 matched the Hub's,
  section 11) is recorded as `{path, sha256, sizeBytes, modifiedNs}`, and every link made. It is shared by all quantisations and all
  repositories: the Qwen4 IQ4_XS and UD-Q4_K_XL sets share their second shard (same size and hash, measured).
- **Linked, not downloaded**: before a shard becomes a row, the lookup is asked for a file with the shard's SHA-256 and size. A candidate is
  used only when ALL hold (else it is dropped from the lookup and the shard is downloaded): its recorded path is under `models.dir`
  literally (no `..`), it is a regular file and not a symbolic link (`symlink_metadata`), its real path (`canonicalize`) is the real path of
  `models.dir` joined with the same relative path (so no folder on the way is a link out of it), its size and modification time equal the
  recorded ones, and **its SHA-256 read again now** equals the shard's (size and time are not proof: the file is read whole before the
  link, off the request's thread, without holding the lookup). Then a **hard link** is made at the shard's place (`dest_path`, inside
  `models.dir`): the nearest folder that exists on the way is checked to be inside `models.dir` before any folder is created, and the
  created folder again after; no path is followed, the data is shared, and deleting one name keeps the other's data. A hard
  link that fails (another file system, a full disk) falls back to downloading that shard. The link is recorded in the lookup.
- Every finished checked file is recorded; a file deleted by KAgent leaves the lookup (13B.4); an entry whose file is gone or changed is
  dropped the next time it is asked for.
- **Trust on first use**, as section 11: the list names a repository and a file, not their content. Each file's size and SHA-256 come from
  the Hub's answer at the start (branch `main`), and the download is checked against that answer, so a file the repository replaced
  later (requantised, or by someone who took over the account) is downloaded, checked against its new hash and run with the measured flags
  of the old one. Not built: a revision and a SHA-256 per file in the list entry, which the Hub's answer would then have to equal.

### 13B.4 Remove

- `DELETE /api/local-models/catalog {id, sizeMb}` (the owner's click; no tool and no `/api/agent/*` route reaches it): only an id of a
  llama entry (else 400). `sizeMb` must equal the size the page showed (the sum of the entry's files found, in MB), else 409, as section 11's
  delete. A setting that names the model (`<KAgent's router provider>::<preset id>`) refuses it with 409, as an Ollama removal does.
- **Refused whole, before anything changes** (409, nothing unloaded, nothing deleted):
  - a file at one of the entry's places that is a symbolic link, not a regular file, reached through a folder that is a link, outside
    `models.dir`, or not in the library scan: "<path> is reached through a link or is not a regular file of the models folder: nothing was
    deleted". Remove answers 204 only when every file of the entry was removed (a hard-linked shard loses only this model's name).
  - a download of the model in the downloads list (a row of the entry's repository and one of its files, a row whose `dest` is one of its
    places, or a row with the SHA-256 the lookup holds for one of its files, a shard it shares): "<name> is still downloading: cancel the
    download first".
  - a request in flight while the model is loaded or loading in the router: "the model is answering a request; try again when it is done".
    Stage A counts the requests in flight to the router as a whole (13.4), not per model, so any request in flight counts while this model
    is loaded or loading; stage A's rule is used as it is.
- **Unload first**: when the router runs and the model has a preset, `POST /models/unload?wait=1` (13.7); its answer of exactly "model is not
  running" (the router's 400, facts file) is fine; any other failure stops the removal with 409/502 "<name> could not be unloaded from the router: <reason>; nothing was
  deleted". No router running: nothing to unload.
- **Then delete**: only the entry's files that the library scan found at their computed places under `models.dir` (never by a pattern,
  never a file added from disk, never a `.part`), one by one, each checked again as above. A shard that is a hard link
  shared with another installed model loses only this model's name: the other model keeps its own name and so its data. The deleted paths
  leave the lookup; the folders the download made go with their last file, the models folder stays. Then the presets change (13.4) and the
  provider row is switched off (13.5).
- No pull, no register, no Modelfile, no Ollama call for a llama entry, at install or remove.
- Known item of stage A, not changed here: the library's own delete (`DELETE /api/local-models/library/file`, section 11) unloads the
  router's model without looking at requests in flight, so it can cut a request that is answering.

### 13B.5 The page

- The llama entries are rows of **"Recommended"** on Download models (runtime llama.cpp), shown whether or not Ollama runs.
  Each row: the name, the id in mono, the size, "needs 2 x 12 GB" and the placement on this machine (`allCards`: "Split across 2 cards ..."),
  the note, and one of:
  - **Install** (a `POST /api/local-models/downloads {repo, file}`), disabled with the reason when the placement is `tooBig` ("This machine
    has <cards>; it needs <needs>"). This is the page's check only: the route starts a download of any repository and file the owner
    asks for (section 11), so a model too big for this machine can still be downloaded through it.
  - **Progress**: the rows of the downloads whose repository is the entry's and whose file is one of its `files`; a bar of the bytes of all
    files (files already in place count as done), "<done> of <total>", and Cancel (cancels each of those rows). A paused or failed row says
    so with Resume (each paused or failed row of the entry) and its error.
  - **Installed** with the router's id, "Incomplete: k of N parts" when only some are there (Install then downloads the rest), and
    **Remove** (a confirmation that names the size) on both, an installed and an incomplete model, disabled while a setting names it.
- When `llama-server` is not installed the card says so once (the hint of 13.1); Install still works (a download needs no binary).

### 13B.6 Tests (fakes and temporary folders only, no network)

- The shipped file parses, every llama entry passes the check, ids are unique, the Qwen4 entry is the first llama entry with its flags; the
  check refuses a hostile repository, file, folder (`..`), flag value (`;`, a space, a line break), `needs` and context, and an Ollama entry
  with flags.
- The presets: a found file at the entry's place gets the entry's flags and context (the Qwen4 section of 13.2 byte for byte from the
  entry); the same file name elsewhere does not; a split set with a missing shard gets no section and a note.
- Against the fake Hub (`hub/fake.rs`): a split set downloads as one row per shard with each shard's hash, both checked, both in place; a
  shard with a wrong hash fails and is deleted while the other stays; a shard already downloaded for another quantisation is hard linked (no
  request for it to the fake Hub, same inode) and recorded; a lookup entry whose file changed, is a symbolic link, or lies outside
  `models.dir` is not linked and the shard is downloaded; a shard without a hash refuses the whole set; free space is counted for the
  shards that come down only.
- Installed and remove: installed only with every shard; remove unloads through the fake router first and stops when the unload fails;
  "model is not running" is fine; a linked shard shared with another installed model keeps that model whole; only the entry's files go (a
  `.part`, a file added from disk and another file in the folder stay); the size check; the setting check; an Ollama id is refused.
- Web (`scripts/test-local-models-web.py`, a mocked API): the llama card without Ollama, Install posts the repository and file, progress
  over two shards, Cancel, Installed with Remove and its confirmation, Incomplete, Install disabled on one card, dark and light.

### 13B.7 Not verified

- The Hub paths of both entries (Qwen4 35B-A3B UD-IQ4_XS and Qwen3.8 27B UD-IQ2_XS): taken from the measurement's folder layout, not
  checked against the live Hub, and no hash of theirs is in the list (trust on first use, 13B.3).
- Whether the router's `/models/unload?wait=1` waits for requests in flight to that model (not in the facts file); remove refuses while
  one may be in flight instead (13B.4).
- A real download of a split model from the Hub (the fake Hub serves the shards), and a real router loading a split model whose second shard
  is a hard link (the measurement used a symbolic link to Ollama's blob, which loaded).
- Embeddings through the router: not built, waits for the measurement.

## 13C. The callers (v0.0.3, stage C)

Plan: `plans/llama-cpp-switch.md` (local), stage C. Facts: the two facts files of section 13. The daemon's own model calls that went to
Ollama's `/api/chat` with a fixed 4096 context go through the provider layer (`ProvidersClient`, which reaches KAgent's router, section
13.5) when their model runs in KAgent's router. **A model that is Ollama's keeps its Ollama path until stage E**: nothing of Ollama's
provider, pull, register, keeper or adapter is removed here. **The removal of the keeper (`keepalive.rs`, `keep_alive`) and of `ollama list` / `ollama rm` from health moved from this stage to stage E** (the plan's stage C text said otherwise; the plan is to be read with this note).

### 13C.1 A projector in the preset (vision)

- A model reads images in the router only with its projector (`--mmproj FILE`, facts 7). The presets writer (13.2) gets a key `mmproj`
  (the probed long name without its dashes), written right after `model`, with the projector's absolute path. It is checked like the
  model's path: a projector path that is not UTF-8 or has a character of 13.2's list is not written and the page says "<model id>: its
  projector <path> cannot be offered: <what>"; the model keeps its section without vision.
- **Which projector** (not in the facts beyond the `--models-dir` layout, facts 1: a folder with the model and a file named `mmproj*`;
  the smallest safe default, **not verified**): a `.gguf` regular file whose name contains `mmproj` (any case) in the model's OWN folder.
  - For a file under `models.dir` (a download: one Hub repository per folder, section 9) the folder's projector belongs to every model in
    that folder (the quantisations of one repository share it).
  - For a file added from disk, only when its folder holds exactly one model (a split set counts as one); a folder with several models
    and a projector gives none of them one, with the note "<folder> holds several models and a projector: none was given it".
  - Several projectors in one folder: the one whose name has `f16` and not `bf16`, else the first by name (the choice is not measured).
- A row's `vision` role (section 9, `guess_roles`) in the router's provider (13.5) is given only when the preset carries a projector
  (an architecture that ends in `vl` without one cannot read an image in llama.cpp). A binary without `--mmproj` gets no `mmproj` key
  and the page says "this llama-server has no --mmproj: a model's projector is not loaded, it cannot read images".
- KAgent's router rows get `supportsJsonSchema: true` when the row has no value of its own (the router takes `response_format` with a
  JSON schema, facts 3), and `supportsImage` true exactly when the row has the `vision` role (so the Vision picker of Settings -> Models,
  which lists only models that read images, offers it).
- **The rows are worked out again at every router start** (after review 1; before, only a new row got its roles and flags, so a stale
  `vision` role stayed and `supportsImage` could not follow the projector). What KAgent works out: the roles other than `chat` and `live`
  (`vision`, `embedding`), `supportsImage` (true exactly when the row has `vision`) and `supportsJsonSchema` (true). Vision comes and goes
  with the projector line of the presets file: a projector deleted, or a binary without `--mmproj` (the writer leaves the line out and
  the `vision` role leaves the row with it), takes vision away at the next start; a projector added later gives it.
- **An owner's choice is told from a derived value by a marker on the row** (`routerWrote` in `providers.json`: the roles, `supportsImage`
  and `supportsJsonSchema` KAgent wrote at the last start; the same pattern as `rolesPinned`, which is the owner's mark for `chat` and
  `live`). A value on the row that differs from what KAgent wrote is the owner's and stays (the owner's `chat`/`live` set stays, KAgent's
  own `vision` still follows the projector). A value equal to what KAgent wrote counts as KAgent's (an owner who sets that same value
  has made no choice). A row with no marker (from before) is refreshed whole once.
- **No image to a row without `supportsImage`**: `router_pick("vision")` requires `supportsImage` true besides the role, and the look
  itself (`look_router`) refuses a resolved row whose `supportsImage` is not true, before the request is built, with "<ref> does not read
  images (its projector is missing): pick another vision model in Settings" (this also covers a `visionModel` set by hand).

### 13C.2 Screen watch (`screen_watch/vision.rs`)

- Which model looks (screen-watch.md section 2, step 3) is unchanged for the setting: `visionModel` when its provider is local. Without
  it: the installed Ollama vision model as before (Ollama first until stage E), else an enabled row of KAgent's router provider with the
  `vision` role (the largest file first, as the Ollama pick), else the refusal of section 4. The router's rows exist after its first start
  (13.5): before it, a router model is not picked by itself, only by the setting.
- A look at a router model is ONE request through the provider layer: `ModelRequest` with the prompt as the user message and the frame
  as an image part (`ImageRef` with its pixels, `image/jpeg`, never written anywhere), `max_output_tokens` 160, temperature 0,
  `response_schema` `{met: boolean, note: string, confidence: number}` (required: `met`), no tools, no system text. No `num_ctx`: the
  context is the preset's. The answer is read by `look.rs` as before (a reply that is not the JSON counts as unreadable).
- **A stopped watch cuts its look**: the watch's cancel token goes through `look_local`, `look_router` and `ask_router` to the request, so
  the request leaves the router's in-flight count at once (a waiting restart and `router_serve` no longer wait up to 240 s for it).
- **What reaches the page**: `ask_router` turns an error of the provider layer into a sentence of our own: "the local model answered
  <status>", "the local model did not answer", "the local model did not start answering in time", "the request was stopped", else "the
  local model could not be reached". Never the address, never the router's body, never a header or key. The log (debug) keeps at most
  300 characters of the error with every web address cut out.
- **Privacy, unchanged and checked at execution** (security work): the look refuses before anything is sent when the model's provider is
  not local (`is_local`) or the ref no longer resolves, with "Screen watch sends frames to a local model only: <ref> is not local". The
  frame never goes to another provider by this path; `cloudConfirm` stays the only way a frame leaves the machine.
- The model's answer is data: it is parsed for `met`, `note` and `confidence`, never run or followed; the note is shown and spoken as text.

### 13C.3 The markets reader (`markets/model.rs`)

- `localModel` on: the installed Ollama `chat` model of section 6 of markets.md first (until stage E), else an enabled row of KAgent's
  router provider with the `chat` role and no `embedding` role (the smallest file first: light and quick), else the cloud rule as before.
- A router model is asked through the provider layer: the prompt of markets.md section 6 as the user message, `max_output_tokens` 160,
  temperature 0, `response_schema` the classification object (`event_type`, `assets`, `direction`, `scope`, `novelty`, `confidence`),
  no tools. The answer is read tolerantly as before; the headline and the answer are data.
- **One failure ends the asking for a pass**: the first error or timeout of a model in a pass (`Markets::enrich`) means no more headlines
  of that pass are asked (they stay unclassified, exactly as when no model is there), so `poll_prices` and `announce` wait at most one
  limit (240 s, the first request may load the model), not ten. The next pass asks again. The markets reader has no stop signal of its
  own, so its asks carry a token that is never cancelled.

### 13C.4 No keep-alive for a router model

- `ModelOptions.keep_alive` and the keeper (`footprint.md` section 7.4) are for Ollama only. A request to a model of a router provider
  (`is_router`: KAgent's own or one at another address) never asks the keeper and never carries `keep_alive`, whatever its API type; a
  test pins it. The field stays on `ModelOptions` for Ollama until stage E removes it with the keeper.
- What lets a router model go: the router's idle sleep (`--sleep-idle-seconds` = `models.idleMinutes` x 60, at most 60 on battery,
  read at the router's start, 13.4; facts 8: the model and its KV cache leave the memory, the next request loads it again, about 30 s).
- **Not built** (the facts have no per-request equivalent): the one-off callers' "30 s" (a title, an image read, a compaction, a training
  call) and the unload right after a scheduled task ends. For a router model these wait for the router-wide idle time.

### 13C.5 Training through the router (`training/host.rs`)

- **The trained model**: when `llama-server` is found (13.1), "register" (training.md section 11) is: the file is in the library
  (`models.dir/trained/<label>/<label>.gguf`, inside the scan's depth), so it has a stable preset id (13.2) and a section of its own;
  the router is started when it is not running, and restarted once when its provider has no row for that id yet (the rows are written
  at a start, 13.5). Another request in flight (a screen watch's look, a chat turn) defers that restart until it ends: `router_serve`
  waits for it, at most `Cfg::gate_wait` (300 s), before it looks for the row, and after the limit fails with "the local router could
  not restart for the new model: other requests were still running after <n> s" (never "no preset" for a restart that did not happen). The model ref is
  `<router provider>::<id>`; `ollama_name` of the run's model keeps the id (its name in the local runtime). Without `llama-server`,
  Ollama's registration as before.
- **Unregister** of a router model: when the router runs, `POST /models/unload?wait=1` for its id ("model is not running" is fine); the
  file and its preset stay (every file of the library has one). An Ollama registration of the same file is removed as before.
- **The base**: an enabled row of KAgent's router provider whose id is the student's `id` (a library file named `<student id>.gguf`)
  first, else the student's Ollama tag as before. Neither: the run fails with "the base model <name> is not in the local runtime: add
  its GGUF to the library as <student id>.gguf, or run ollama pull <tag>, then Resume".
- `ref_of` of a name (the offer's "Use this model for", the eval) finds an Ollama model first, then a row of KAgent's router provider of
  exactly that id. A preset id has no `:` or `/` (13.2), so it never equals an Ollama name.
- The gate of training.md section 10 is unchanged: a loaded or loading router model counts as loaded (a sleeping one does not).
- The teacher's "this machine" (training.md section 18.3) is unchanged: loopback, or KAgent's own router.

### 13C.6 Health cleanup by model files (`health.md` section 7.2)

- Files and folders of other programs in a shared models folder are never offered to the trash (`models-folder.md` sections 4 and 5, part 4).
- KAgent's models folder is listed **per model file**, not per top-level folder: every `.gguf` that is not a projector, to the library's
  depth (3), never through a link. A single file is one item (id `models:own:<path relative to models.dir>`, so a file at the top keeps the id it had), moved to the trash; its
  folder must be inside `models.dir` (resolved, no link on the way). A split model is ONE item named by its first shard with the size of
  all its shards, `listOnly` with "a model of N parts: remove it on the Download models page (Remove), which removes every part". A top-level
  entry of `models.dir` with no model file inside is one item as before (`models:own:<name>`).
- **Leftovers**: a projector (`mmproj`) in a folder that holds no model file, and a later shard (`-0000k-of-0000n`, k above 1) whose
  first shard is gone, are one item each (id `models:own:<path>`, kind "KAgent's own download, left over (no model uses it)"), moved to
  the trash by the owner's click like a single model file and never by anything else. A projector next to a model, and the shards of a
  whole set, are not listed. A folder that holds only such leftovers is not a second item.
- **In use**: a file whose preset id (`<data>/models/preset-ids.json`) is the model part of any `<provider>::<model>` string of the settings
  is `inUse` ("in use by KAgent: a model in the settings is <id>"), besides the name rule of section 7.2 and the process that holds it.
- **The prompt cache** `<data>/prompt-cache/` (13.4) is one item "llama.cpp prompt cache" with its size, `listOnly`: "kept under
  footprint.promptCacheMaxMb by the sweep; lower that setting to free it" (deleting its files under a running router is not verified,
  13.9). Nothing else of the data folder is listed.
- No `ollama list` / `ollama rm` for a llama model: Ollama's own models are still listed through `ollama list` until stage E.

### 13C.7 The prompt prefix stays the same between turns

- A change near the start of a request costs a full read of the prompt (19 s for 20,000 tokens, measured). A test renders the OpenAI-chat
  body (what the router gets) of two consecutive turns of one conversation through the real agent loop, with the time note on, and
  asserts byte equality of the system text and the tools, and that the second request's messages start with every message of the first,
  serialized byte for byte, up to the new message.

### 13C.8 Tests (fakes only: the fake router of stage A in the test process, no real llama-server, Ollama, screen or feed)

- Presets: a projector next to a downloaded model is written after `model`; several projectors pick by the rule; a disk folder with two
  models gives none; a projector path with a hostile character is left out and the model stays; the `vision` role only with a projector.
- Screen watch: a look at a router model sends one chat request to the fake router with an image part and the JSON schema, and reads the
  answer; a visionModel that is not local is refused at the look and nothing is sent; the router vision row is picked without a setting.
- Markets: a router chat row reads a headline with the schema; an embedding row is never picked.
- Keep-alive: a request to a router row never reaches the keeper and has no `keep_alive` in its body.
- Training: register through the fake router gives `local::<id>` and the evaluation's request reaches the fake router with that id;
  unregister unloads; the base by the student's id.
- Health: per-file items, a split model listOnly, a preset id named by a setting is inUse, the prompt cache listOnly, a trash of a model
  file in a subfolder works and one through a link is refused.
- The prefix test of 13C.7.
- After review 1 (`tests_callers_fix.rs`, `store/router.rs`, `markets/tests/classify.rs`, `tests_own_models.rs`): projector deleted then
  added again turns vision off then on and the row is not picked while it is off; a look at a row without `supportsImage` sends nothing
  (the fake's request count); a stale role without the flag is not picked; the owner's value survives a start; a binary without
  `--mmproj` takes `vision` from the rows; a failing model is asked once in a pass; a cancelled look frees the router's flight; an error
  from the router shows only the status; `router_serve` waits for a deferred restart and fails clearly after the limit; leftover
  projector and shards are listed.

### 13C.9 Not verified

- A real router reading an image with a projector from a preset (the key and the projector choice follow the documentation and the
  folder layout; no vision model was run in the router), and how a real model follows the JSON schema.
- Whether two models of one folder really share a projector (the Hub's usual layout, not checked per repository).
- A real trained model loaded by the router, and the restart for its preset during a real evaluation.

## 13D. Moving an Ollama install to llama.cpp (v0.0.3, stage D; security work and a migration)

Plan: `plans/plan-llama-migrate.md` (local). Facts: `plans/facts-ollama-store.md` (Ollama v0.40.21 and llama.cpp b12973/b13435
sources; where it and the plan differ, the facts win and this section follows them). Stage E (removing Ollama) is not part of this.
The migration never creates the models folder and refuses when it is not `ready`; its target becomes `<models.dir>/kagent/from-ollama/`
in part 4 (`models-folder.md` sections 3 and 4).
The owner moves the models Ollama already has on disk into the library of section 9, so KAgent's router (section 13) serves them,
and the references to them move with them. Nothing of Ollama is changed: its folder is only read, and no Ollama API that changes
anything is called. Every step can be undone. **Started from the page only, by the owner's click: there is no tool, no setting, no
CLI command and no MCP or agent route that reaches it.**

Code: `crates/kagentd/src/local_models/migrate/` (`store.rs` Ollama's store read as data, `plan.rs` the preview, `refs.rs` finding
and rewriting references, `files.rs` hash, link and copy, `journal.rs`, `apply.rs`, `undo.rs`, `http.rs` the routes).

### 13D.1 Ollama's store, read as data (`store.rs`)

- **The folder**: the `folder` the owner typed on the card, else the first that exists of `OLLAMA_MODELS` (KAgent's own environment,
  not the service's), `~/.ollama/models`, `/usr/share/ollama/.ollama/models` (facts 1; `pull.rs` `models_dir`). It must be an absolute
  path to a folder that is not a symbolic link ("<folder> is a link: type the folder it points to"); `manifests`, `manifests-v2` and
  `blobs` under it must not be links either. No folder: the preview says "no Ollama models folder at <candidates>" and offers the field.
- **Manifests**: two trees, `manifests/<host>/<namespace>/<model>/<tag>` and `manifests-v2/<host>/<namespace>/<model>/<tag>` (facts 2;
  v2 spells the default host `ollama.com` and a `:` in a host `%3A`). A manifest is read only when it is a regular file (its own
  directory entry type, never followed) of at most 64 KB at depth exactly 4. The walk never follows a link, reads at most 10,000
  entries, and skips (with a note) a name over 200 bytes, not UTF-8, with a control character, `.`, `..` or a leading `.`.
- **The model's name**, as `/api/tags` and the Ollama provider's rows name it: `<model>:<tag>` for the default host
  (`registry.ollama.ai` or `ollama.com`) and namespace `library`; `<namespace>/<model>:<tag>` for another namespace of the default
  host; `<host>/<namespace>/<model>:<tag>` otherwise (`%3A` read back as `:`). The same name in both trees: `manifests-v2` wins
  (Ollama's lookup order, facts 2).
- **The manifest JSON** (facts 2): `schemaVersion`, `mediaType`, `config {mediaType, digest, size}`, `layers [{mediaType, digest, size}]`,
  `runner`, `format`, `manifests` (the children of a manifest list, `application/vnd.ollama.manifest.list.v2+json`). Unknown fields are
  ignored (it is Ollama's format, not KAgent's config). A list takes its child with runner `llamacpp`, else `ggml` (the Linux order of
  facts 2, `mlx` never). At most 64 layers.
- **The engine is the manifest's `runner`, never a config field.** `llamacpp`, `ggml` and no runner (a legacy GGUF manifest, facts 2)
  can be offered. `mlx`, `format: safetensors`, any other runner: "cannot be moved: <runner> is not a GGUF model llama.cpp reads".
- **A digest** must match `^sha256:[0-9a-f]{64}$` (upper-case hex is refused: Ollama writes lower case, facts 4). The blob path is BUILT
  from that hex only, `<folder>/blobs/sha256-<hex>`, never taken from the manifest. Blobs are never listed, so the other names of
  `blobs/` (`.ollama-split-*` folders, `*-partial` parts, temp files `sha256-*`, facts 4) are never seen.
- **Layers** (facts 3): `application/vnd.ollama.image.model` is a GGUF of the weights (several for a split model), `.projector` a
  separate vision projector (the first is used, as Ollama does; facts 6), `.template`, `.system`, `.license`, `.params`, `.messages`,
  `.prompt` and the deprecated `.embed` are Ollama's own and are not moved. Any other type (`.adapter`, `.draft`, `.tensor`, `.json`,
  unknown): "cannot be moved: it has a layer of type <type>". No `.model` layer, or a config with `remote_host` (a cloud model):
  "cannot be moved: no weights on this machine".
- **The config blob** is read under the same rules (a digest, a regular file of at most 64 KB) for `model_format` and `remote_host`.
- **A split model** is one `.model` layer per shard, each a complete GGUF with its own `split.no` (0-based, u16) and `split.count`
  (facts 3, 8). The shards are ordered by `split.no`, never by the manifest order. Refused (listed, not moved): a set whose
  `split.count` differs between shards or from the number of `.model` layers, a `split.no` missing, repeated or out of range, a single
  `.model` layer whose `split.count` is above 1, or several `.model` layers without split keys.
- **Each blob opened** for its header or hash: its `symlink_metadata` must be a regular file, it is opened read-only with
  `O_NOFOLLOW`, its canonical path must be `<canonical blobs>/sha256-<hex>`, and its size must equal the manifest's `size`.
- What is read (names, tags, media types, the config, GGUF metadata) is data: it is shown as text on the page and never reaches a
  shell, a prompt or a path other than the ones built here. No model sees it: the migration is not a tool.

### 13D.2 The preview (`plan.rs`, `refs.rs`; `GET /api/local-models/migrate`)

Reads only; changes nothing. For each model of the store:
- `kind`: `embedding` (architecture with `bert`, `library.rs` `guess_roles`), `vision` (a separate `.projector` layer), `chat`, or
  `unknown` (no header could be read).
- `action`:
  - `link`: the blob and `models.dir` are on the same file system and the blob is ours, so a hard link is expected;
  - `copyIfAllowed`: another file system, or a blob owned by another user (`fs.protected_hardlinks` refuses a link then); copied only when
    the owner ticks "copy when a link is not possible" for the run;
  - `alreadyInLibrary`: a model KAgent registered itself (`registered.json`, section 12): its references map to that library file's
    preset; nothing is linked; or a single-file model whose blob SHA-256 is already in `shards.json` (13B.3) as a usable file;
  - `alreadyMigrated`: the target exists and is the blob (`(dev, ino)` equal);
  - `skip`: with the reason (cannot be moved, an embedding model, a split set refused, a blob missing or wrong).
- `target`: `<models.dir>/from-ollama/<slug>/<slug>.gguf`; a split model `<slug>-0000k-of-0000N.gguf` (the router finds the other
  shards next to the first, facts 8); a separate projector `mmproj-<slug>.gguf` in the same folder (one model per folder, so the
  projector belongs to it alone, 13C.1). `slug` = `<model>-<tag>` lower-cased, every character outside `a-z 0-9 . _ -` made `-`, no
  leading `.` or `-`, at most 100 characters, and it passes `safe_part`. An empty slug is `model`; a slug whose folder another model
  takes (or that holds another file) gets `-<first 6 hex of the digest>`. Two tags with the same model digest share one folder.
- `presetId`: the PREDICTED id (`presets::model_id` of the target, and the hash suffix of 13.2 when the id is taken). The apply never
  uses it: it reads the real id after the router restarted.
- `projector`: `separate`, `none`, or `maybeMerged`: no projector layer and an architecture of the vision list of facts 6 (`gemma3`,
  `gemma4`, `qwen35`, `qwen35moe`, `qwen25vl`, `qwen3vl`, `qwen3vlmoe`, `mistral3`, `deepseekocr`, `glmocr`, `llama4`,
  `nemotron_h_omni`). **A model with a merged projector gets no vision role and no `mmproj`**: its vision tensors load only in Ollama's
  patched server (facts 6). It may still be moved as a chat model; whether its file loads at all is what the load test (13D.3 step 5)
  finds out. Old-format Ollama GGUFs (the compatibility table of facts 6) can fail the same way: **a reference is rewritten only after
  the router loaded the file**. The preview says both in words.
- `chatTemplate`: the header has `tokenizer.chat_template`. `split`: the number of shards (1 for one file). `sizeMb`.
- `refs`: every reference `<ollama provider id>::<model>` found, each `{at, old, new | null, why}`:
  - Settings: every string of the settings (walked as `provider_migration.rs` walks them), `at` a path such as `chatModel` or
    `routing.routes.main.entries[1].model`. **`memory.embeddingModel` is never rewritten** ("embeddings stay on Ollama in this version",
    section 13D.6). `imageModel`, `videoModel`, `musicModel` and speech places are kept ("not a chat or vision place").
  - `<config>/agents/<name>.md`, `<config>/workflows/<name>.yaml` and `<config>/flows/<name>.yaml`: only a line that is exactly `<indent>model: <ref>` (the ref may be
    quoted); `at` is `agents/<name>.md:<line>` or `workflows/<name>.yaml:<line>` (`flows/` the same).
  - Matching is exact: the provider id equal, and the model equal to the store's name or equal through `:latest` (`ollama::same_id`).
    `qwen2.5:7b` never matches `qwen2.5:7b-instruct`, and a ref inside free text is not one.
  - A route entry (`routing.routes.<name>.entries[i].model`) is a place of the strongest kind among the places that name the route
    (`route::<name>`: `visionModel` makes it a vision place) and of the route's own `job` (`vision`); with none it is a chat place.
  - `new` is `<router id>::<presetId>` when the model can be moved and the place can take it: `visionModel` needs `kind` vision (a
    separate projector); the chat places need a chat template. Otherwise `new` is null and `why` says why ("no file on this machine",
    "a model with a merged projector reads no images in llama.cpp", "the file has no chat template").
  - Not rewritten and not listed: a conversation's own `model` (session meta), runs, training runs, `memory-vectors.json`.
- `projectRules`: each rule whose `providers` list names a migrated Ollama provider, with the router id that is added after it.
- `providers`: each Ollama provider (template `ollama` or API `ollama-native`) with `local` (its base is loopback, `pull.rs`
  `is_local`), whether it would be turned off (`disableAfter`) and what keeps it on (`keptBy`: the refs that stay). Only loopback
  providers are migrated; another one is listed "not migrated: not on this machine".
- `ownerValues`: the owner's values on the Ollama rows of moved models (context window, pinned roles, the tool flag). They are not carried
  over (the router row has its own values from the file); the preview lists them so the owner can set them again.
- `ollamaRunning`: `GET /api/tags` answered (read only, 3 s). It is only shown (and left out of the `planId`): the manifests on disk
  are what is read, and nothing is compared with what `/api/tags` lists. When Ollama does not run, the note says the files on disk are read. `router: {installed, providerId}`. `diskNeededMb` (the sum of `copyIfAllowed`), `freeMb`.
- `planId`: the SHA-256 of the answer without `planId`, `ollamaRunning`, `freeMb` and `notes`.

### 13D.3 Apply (`apply.rs`; `POST /api/local-models/migrate {planId, copy, folder}`)

The preview is computed again; a different `planId` is a 409 ("something changed since the preview: look again"). A run that is
active is a 409. The answer is 202 `{id}` at once; the work runs in the background with its progress as `ollamaMigrationChanged`.
Its folder is `<data>/migrations/ollama-<yyyymmdd-hhmmss>/` (0700; files 0600): `plan.json` (the preview), `journal.jsonl`, `backup/`,
`report.json`. **Write-ahead**: every action has a journal line `{seq, step, phase: "intent", data}` written and fsynced BEFORE it, and
`{seq, step, phase: "done" | "failed", data}` after; a journal line that cannot be written stops the run before the next action. Each
attempt (apply, continue, undo) starts with a `begin` line and ends with an `end` line `{state}`.

1. **Lock**: `<data>/migrations/ollama.lock` made with `create_new`, holding `{pid, start, run, startedAt}`; `start` is the start time of
   that process (field 22 of `/proc/<pid>/stat`). A lock is stale only when its pid is gone or that pid's start time is not `start` (the
   pid was reused, or the lock has none): then it is removed with a log line. A lock of a live process is a run that is active, whether
   it is this daemon or another one. The record `active` that makes every other apply, continue and undo answer 409 is cleared when the
   work ends, by a drop guard, so a panic in the work (the run then ends `failed`) does not leave it set.
2. **Backup** before the first write: `settings.json`, `providers.json`, `<data>/models/preset-ids.json`, `<data>/models/shards.json`
   and every profile and workflow file the plan names are copied into `backup/` (0600), read back and compared by SHA-256. A failure
   stops the run with nothing changed. The backup may hold provider keys: it stays until the owner deletes it on the card.
3. **Files**, one model at a time, off the request thread, cancellable between 64 MB chunks: the blob is opened as in 13D.1, its
   SHA-256 must equal the digest and `gguf.rs` must read its header. It is hard linked to `<target>.migrating` (not `.gguf`, so the
   library scan never sees it), and the temp is checked: `symlink_metadata` a regular file, `(dev, ino)` equal to the open blob's, the
   same size. Then it is put into place by `link(temp, target)` and the unlink of the temp, never by a rename: a target that
   appeared meanwhile makes the link fail (`EEXIST`) and is never replaced. The target's folder is checked inside `models.dir` before it is made and after (13B.3).
   - A link that fails with `EXDEV` (another file system) or `EPERM` (`fs.protected_hardlinks`) is copied only with the tick: free space
     of `models.dir` at least size + 10 % (checked for all copies first and before each), hashed while copying, fsynced, compared,
     renamed. `ENOSPC` removes the temp and fails that model only. Without the tick the model is "kept on Ollama: a link is not
     possible (<reason>) and copying was not allowed".
   - Any failed check removes the temp. A blob that vanished since the preview skips the model with the reason.
   - Each file is recorded in `shards.json` (so a later Hub download of the same shard links to it) and journaled
     `{target, dev, ino, size, sha256, how: link | copy}`.
4. **Router**: `llama-server` not installed: the run ends `filesOnly` ("the files are ready; no reference changed: install
   llama-server, then Continue"). Otherwise the router is started or restarted for the new presets (`ensure_router`,
   `restart_router`, the bounded wait of 13C.5). Still busy after the limit: `waiting`, with Continue. Then the REAL preset id of each
   target is read (`library_ids`) and its row must exist (`router_row_ref`).
5. **Load test** of each model a reference will point at: `POST /models/load`, `GET /models` every 2 s until `loaded` (at most 180 s)
   or `failed`; a chat model then gets one chat request with `max_tokens: 1`; then `unload?wait=1` unless it was loaded before. A
   model that fails keeps every reference on Ollama, and the report says why (an old-format file, a merged projector).
6. **References**: one is rewritten only when its model passed steps 3 to 5 and the router row has the role the place needs (a vision
   place: the `vision` role and `supportsImage`, so a vision route's entry too; chat places: `chat` and a chat template); otherwise it is
   left and listed in the report with the reason. Never `memory.embeddingModel`.
   - Settings go through the owner's settings path (`settings_apply::apply`: the role checks, the settings lock, the save, the
     after-change steps, `settingsChanged`), with a patch that holds the whole rewritten value of each top-level key that changed.
     **Right before the write the settings are read again and a top-level key is written only when its value is still the one the plan
     read**; one the owner changed meanwhile is left, reported "changed meanwhile", and the others go on (undo does the same).
   - Profiles and workflows: only the line found, written atomically with its mode kept.
   - Each change is journaled `{at, path, old, new}` (`path` the settings path as a list of keys and indexes).
7. **Project rules**: the router id is added right after the Ollama id in each `providers` list that names it. Journaled.
8. **Provider**: a migrated Ollama provider is turned off (`enabled = false`) only when no string of the settings (routes and the
   embedding model included) and no line of a profile or workflow still names `<id>::`, and every model row of it moved. Otherwise it
   stays on and the report names what keeps it: the place that still names it, and each model that stays on Ollama (a model that failed
   the load test, cannot be moved, is an embedding model, or has no file here). Nothing is deleted from `providers.json`. Journaled
   `{provider, enabledBefore}`.
9. `done`: `report.json`, a notice "N models moved to llama.cpp; M references kept on Ollama", the lock removed.

### 13D.4 Undo, cancel, continue, an interrupted run (`undo.rs`)

- **Undo** (`POST .../{id}/undo {deleteLastCopy}`) puts back what it changed and says what it left. Order: first the provider, the
  project rules and the references go back (the journal in reverse) and the settings patch is written through the owner's settings path;
  only when it is saved are the files looked at, against the settings that are saved now. When the save is refused or fails, every file
  stays, the run is `failed`, and the report says "the settings were not put back". A provider is turned on again only when it is still
  off; an added project rule id is removed when it is still there; a ref gets its old value back only when its value now equals the
  journaled `new` (otherwise "changed since, left"); a target is removed only when its `(dev, ino)` and size equal the journal's and
  nothing names its preset id: no setting, no `model:` line of a profile and no line of a workflow. **The last copy is kept** unless the
  owner ticks "also delete the last copy" (stage E's one-way door): a link whose `nlink` is 1 (Ollama's own copy is gone), and a COPY
  unless Ollama's blob `blobs/sha256-<sha256>` still exists as a regular file of the journaled size. The `shards.json` entries the run
  added are removed; the router restarts when idle (presets changed). The backup stays; the report lists the `cp` commands that restore it
  by hand (every path quoted for `sh`: a `'` in a file name is written `'\''`). Undo of a run older than the newest is a 409 ("undo the newer run first").
- **The journal is data when it is read back.** Before undo removes a `target` it must lie inside `<models.dir>/from-ollama` (the `inside`
  check of the files step: no `..`, no link on the way, not the folder itself) and end in `.gguf`; before it rewrites a journal-named
  `file` that file must be one of the profile or workflow files KAgent lists (`<config>/agents/*.md`, `<config>/workflows/*.y(a)ml`, `<config>/flows/*.y(a)ml`).
  Anything else is refused, reported ("the journal names ... : refused") and never touched.
- **A stop between a step and its line.** Before an undo or a continue the journal is settled: a `file` intent with no outcome whose
  target is inside `from-ollama` and is the placed file (the same inode as the blob, for a link; the same SHA-256, for a copy) gets its
  `done` line and its `shards.json` entry, so undo takes the file out and a continue does not make a second copy in `<slug>-<hex6>`.
  A `ref` or `rules` intent with no `done` line is undone all the same (the compare-and-set of the new value makes that safe: a
  value that is not the journaled `new` is left, and nothing is listed for an intent that was never applied).
- **Cancel** (`POST .../{id}/cancel`): the run stops between steps or chunks; state `cancelled`; Continue and Undo are offered.
- **Continue** (`POST .../{id}/continue`, for an interrupted, cancelled, failed, `filesOnly` or `waiting` run whose LAST ATTEMPT was an
  apply or a continue) repeats apply on a fresh preview with the run's folder and tick, in the same run folder. It is idempotent: a target
  that holds the blob's `(dev, ino)` is `alreadyMigrated`, a ref already rewritten no longer matches. After a failed or interrupted UNDO
  nothing is re-applied: the run says `attempt: "undo"`, the card offers "Undo again" (the undo goes on over the journal; what it put
  back before stays in its report), and the route refuses Continue with a 409.
- **Killed mid-way**: once the daemon has bound its port (so a second daemon on the same data folder that fails to bind changes nothing),
  a run whose last journal line is not an `end` line is `interrupted` at its last step, unless the lock is held by a live process; the
  `<target>.migrating` paths its journal names (and only those) are removed; a stale lock goes. Nothing continues by itself; the card
  offers Continue (after an apply) or "Undo again" (after an undo), and Undo.
- States: `running`, `filesOnly`, `waiting`, `done`, `failed`, `cancelled`, `interrupted`, `undoing`, `undone`.
- `DELETE .../{id}/backup` deletes the run's `backup/` folder (the owner's click on the card, after a confirmation that says the
  by-hand restore stops working; the route takes an `OwnerClick` like apply, continue and undo).
- **The card** (`MigrateOllama.tsx`): Apply asks first and names what changes (the models and how they get a file, the number of
  references, project rules, what is turned off); Undo asks first; Delete the backup asks first; the run shows `report.undo` (what
  was put back, what was left and why; store text only as text); after a failed or interrupted undo the buttons are "Undo again" and
  Delete the backup, never Continue; Cancel is shown only while an apply runs (an undo is not cancelled: the route says 409).

### 13D.5 Nobody but the owner starts it
1. The routes are on the owner-token router only (`server.rs` API table); `route_walk_tests.rs` lists them as owner-only; no
   `/api/agent/*` route and no MCP route reaches them.
2. No tool and no `settings` key starts it (a source test that greps the daemon's files for the core functions and the route paths; it
   is not a registry of tools).
3. `apply`, `continue`, `undo` and the backup's deletion take an `OwnerClick` value whose constructor is private to `migrate/http.rs` (and the tests), so a future tool
   cannot call the core without the route.

### 13D.6 Memory embeddings stay on Ollama (this stage)
Vectors carry the ref that made them and are compared only with the same ref (memory.md section 9); the router has no embedding preset
yet. So `memory.embeddingModel` and `memory-vectors.json` are never touched, embedding blobs are not linked, and the Ollama provider
stays on while it is named. The owner measures whether the router gives the same vectors with `scripts/embed-compare.py` (section
13D.9); a later item adds the embedding preset (default there: re-embed once).

### 13D.7 Security (summary; untrusted input is data)
- Manifests, names, tags, layer types, the config blob, GGUF metadata and `/api/tags` answers are data; their limits are in 13D.1.
- Nothing follows a symbolic link: entry types and `symlink_metadata` only, `O_NOFOLLOW`, canonical paths checked, the `(dev, ino)`
  check after the link (`hard_link` uses `linkat` without `AT_SYMLINK_FOLLOW`, so a swapped-in link would be linked as a link, and the
  check catches it).
- The run folder's journal is read back as untrusted: see 13D.4 (paths re-checked before undo uses them).
- **Nothing in Ollama's folder is ever written, renamed or removed** (a test compares the fake store's names, sizes, inodes, mtimes
  and bytes after apply and after undo).
- Secrets: the backup is 0600 in a 0700 folder. The journal, the report, the answers, the events and the logs hold refs, paths and
  provider ids only, never a provider row's `apiKey` or `headers`, never the router's key (a test greps all of them for a fake key).

### 13D.8 Tests (fakes and temporary folders only; no network, no real Ollama, no real llama-server)
The fake store (`migrate/fake_store.rs`) is written from the facts file and marked "from documentation, not recorded": manifests in both
trees, blobs made from `fixtures/tiny.gguf` (with `split.no`/`split.count` added for a split pair), a projector, a bert embedding, a
`kagent/` model, a manifest list, hostile manifests. `HOME` and the data folders are temporary; the store folder is always passed in, and
under `cfg(test)` the default lookup is an empty list, so no test can look at a real store. The router is stage A's fake
(`fake_router.rs`, with a load that fails). The review's findings each have a test that fails on the old code: a host that refuses the
settings write (`tests_undo.rs`), a copy whose Ollama blob is gone, a tampered journal, a stop between a step and its line for a link, a
copy and a ref (`tests_journal.rs`), a live lock of another process, a panic in the work, Continue after an undo (`tests_lock.rs`), a vision
route, a change made while the move runs, a model that stays on Ollama, a quote in a file name (`tests_places.rs`). The store's snapshot
(names, sizes, inodes, mtimes, bytes) is compared after apply and after undo, for a link run and a copy run. The kill test stops the run
after `files`, `router` and `refs` (not after every step).

### 13D.9 The embeddings measurement (`scripts/embed-compare.py`; the owner runs it)
Whether llama-server makes the same vectors as Ollama for the same file decides the later item that moves embeddings. The script changes
nothing in KAgent and sends its texts only to loopback addresses (it refuses any other host, exit 2).
1. `ollama list` shows the embedding model (for example `nomic-embed-text:latest`). Its blob is the `application/vnd.ollama.image.model`
   layer of its manifest: `<ollama>/models/blobs/sha256-<hex>`.
2. A throwaway server, not the router: `llama-server -m <blob path> --embedding --pooling <the pooling the GGUF names> --host 127.0.0.1
   --port 18999`.
3. `python3 -I scripts/embed-compare.py --ollama http://127.0.0.1:11434 --model nomic-embed-text:latest --llama http://127.0.0.1:18999
   --texts scripts/embed-compare/texts.txt`. The texts file holds 60 texts of 300 to 6000 characters and 20 queries (an entry after a
   line `### text` or `### query`). The script calls `POST /api/embed` and `POST /v1/embeddings` in batches of 16 and normalises both.
4. It prints the dimension of each side, the lowest and the median cosine of each text's two vectors, and for each query whether its 5
   nearest texts are the same in the same order (the ones that differ are listed).
- **Pass**: the same dimension, the lowest cosine at least 0.999 and the same top 5 for all 20 queries (exit 0; a failure exits 1, a
  usage or connection error 2). The owner writes the output to `plans/facts-embeddings-router.md`.
- `--self-test` checks the arithmetic on fixed vectors without a server (equal spaces pass; a bent vector, another dimension and a
  changed order fail; only loopback addresses are accepted).

### 13D.10 Not verified (the owner's checklist)
From the facts file's "What the sources do NOT say" and the plan:
- [ ] Not tested here: a kill after each of the other steps (`backup`, `load`, `rules`, `provider`) and in the middle of a file's copy; the
      production role checks of `settings_apply::apply` on the migration's patches (the tests' host saves without them, so a refusal is
      only simulated); the `/proc` start time of a real daemon that was killed and restarted with the same pid.
- [ ] The bytes of a real manifest and config blob match the facts file (`ls <folder>/manifests*/*/*/*`; one read with
      `python3 -m json.tool`). The fixtures are from documentation, not recorded.
- [ ] The layout of `manifests-v2` and of a manifest list's children in a real store (only Go code was read).
- [ ] Where the service keeps models: `systemctl cat ollama | grep OLLAMA_MODELS`.
- [ ] The owner and mode of the blobs and of `/usr/share/ollama`, and whether a link is possible:
      `stat -c '%d %U %a' <ollama>/models/blobs <models.dir>`, `sysctl fs.protected_hardlinks`.
- [ ] Whether a blob here is an old-format Ollama GGUF (the load test of step 5 shows it in the report), and whether a separate
      projector layer is upstream-clean.
- [ ] Whether a published split manifest can list shards out of order (the order is taken from `split.no` either way).
- [ ] Whether stock `llama-server` accepts the preset key `mmproj` (13C.1) for a migrated vision model, and reads an image.
- [ ] The real router loads each migrated model, including a split pair under `-0000k-of-0000N` names.
- [ ] Tool calling of a migrated chat model with the real 50-tool prompt.
- [ ] The embeddings measurement of 13D.9.
- [ ] Undo on the real install: `diff` the settings and providers files against `backup/`.
- [ ] Ollama's folder unchanged: `find <ollama>/models -newer <run>/plan.json` prints nothing; Ollama still answers after its provider is
      turned on by hand.

## 13E. The conversation with a llama.cpp server (v0.0.3, 2026-12-23)

The diagnosis of 2026-12-23 (a local model did worse in KAgent than in another harness) found that the requests did not match what the server
and the model's chat template expect. Fixes, one per commit of the branch; each applies to a server on this machine (loopback) or to the
chat completions family as said. Fixtures here are "from the diagnosis of 2026-12-23, not recorded".

### 13E.1 A stream that carries an error, or a cut answer, fails the turn with its reason

A 200 answer is not yet an answer. `openai_chat::Reducer::finish` fails the request (the error names the provider) when
- the stream carried an `error` event: its message, cut to one short line (at most 200 characters, white space folded, no URL), the server's text
  is data and never more;
- the answer was cut at the output limit (`finish_reason` `length`) and holds no text or a tool call: "the model's answer was cut at its output
  limit of N tokens: raise it with the model's maxOutputTokens setting, or lower the reasoning level". There is no retry. A cut answer that holds text
  is returned with `stop_reason` `max_tokens` (the text is still the model's).
A 200 that holds nothing is NOT an error, as before this branch: it is `Ok` with an empty answer and the reason in `stop_reason` (`empty`: nothing at
all; `reasoning_only`: only thoughts, no text, no call; the thoughts are not stored). The loop then does what it always did with an empty answer
(`agent/mod.rs`): asks once more, at the last request of the turn runs `limit_empty`, and when the second answer is empty too the turn fails with
`NO_ANSWER` ("the model gave no answer (asked twice)...") or, for `reasoning_only`, `NO_ANSWER_THOUGHT` ("the model only thought and gave no answer
(asked twice)..."). This holds for every chat completions provider.

### 13E.2 The window and the output limit come from the server

A provider on this machine (a loopback address or `localhost`: `local::is_this_machine`) that speaks chat completions has a window the
catch-all rule (1,000,000 / 128,000) does not know, so the loop never compacted (requests reached 65,609 tokens on a 65,536 window).
- **The default rule** (`config/providers.builtin.json`, marked `"lastResort": true`; the generator `scripts/import-zcode-providers.py` writes it in the
  same place): chat completions at a loopback address, any port: window 32,768 and output limit 8,192 (a quarter of the window). It is the LAST resort:
  a field that a rule with a model name of its own set (a local proxy on 127.0.0.1 serving `glm-5` keeps 200,000 / 64,000) is left alone. Ollama's and
  LM Studio's port rules (4,096 / 1,024) stay and come after it, so they still win, as before. `[::1]:11434` now gets 32,768 / 8,192 (it used to get the
  catch-all).
- **The server's own word** (`kagent-providers/src/server_facts.rs`): `GET <root>/props?model=<id>&autoload=false` (a router answers per model; a single
  server ignores the query), with the provider's key, only to the provider's own address when its host is a loopback IP literal (127.0.0.0/8, `::1`) or
  exactly `localhost` (a `*.localhost` name or any other name is refused for this read), no redirect followed (a redirect is a failed read), no proxy,
  3 seconds, at most 1 MiB. `default_generation_settings.n_ctx`
  is the window (under 1,024 or over 8,388,608 it is ignored, a router's own `0` too) and the output limit is `min(16,384, n_ctx / 4)`. `modalities.vision: true` says the
  model reads images (`supportsImage`; anything else says nothing). The answer is data: only those are read. The read is made before the first request to a server that is not a router (so that request is sized by it) and after
  a request to a router (its model is loaded then; the read never starts one), and after a 400 (a full window), at most every 10 minutes for a good answer and every minute after a failure; a failure leaves the default rule. The
  result is kept in memory per provider and model, never written to `providers.json`.
- **A router's model that is not loaded** (resources.md section 1): before the window check of a request, when the window is not known,
  `GET <root>/models` is read under the same checks (loopback only, no redirect, no proxy, 3 seconds, 1 MiB) and cached for the same times.
  Only the number after `--ctx-size` or `-c` in `status.args` is read (1,024 to 8,388,608); no args or a `--parallel` other than 1 is
  unknown. It is used by that check only; `n_ctx` and the owner's `contextWindow` win over it.
- **Order**: the rules, then what the provider's list says, then the server's word, then the owner's own `contextWindow` and `maxOutputTokens`
  of the model row. The owner always wins.
- **The budget** (`context.rs history_budget_tokens`): the budget is the old one (the window less 10%, less the whole output limit, less the prompt and
  tools). Only when that leaves nothing the reserved output is at most a quarter of the window (before, window 65,536 with output 128,000 left nothing
  and every request was cut to the last message). A model with a large output limit and a large window (glm-5v-turbo, 200,000 / 131,072) keeps the budget
  it had (48,928); `tests/history_budget_table.rs` checks every built-in pair.
- **A full window** (`compact::is_capacity_error`): llama.cpp's 400 "request (N tokens) exceeds the available context size" (type
  `exceed_context_size_error`) and its sibling text count as a full window: the turn compacts once and retries before anything else. Only llama.cpp's two
  texts count; OpenAI's `context_length_exceeded` is NOT a capacity error (a test pins it). A full window also drops what was read for that provider and
  model, so the read after the 400 and the retry after compaction ask the server again (a server restarted with a smaller window).
- **When it takes effect**: a turn's window and output limit are taken at its start (`turn_config.rs`). What is read during a turn (after a 400, or on
  first use of a server that was down at start) applies from the next turn. A turn that began before the read finished keeps the default rule for its
  own requests: its config is built once at its start and the loop does not rebuild it, so picking the facts up mid-turn would need a loop change that
  this fix does not make.
- **Read at daemon start** (13E.2a): the daemon reads the facts of the local servers once, in the background, so the first turn after a start is sized
  by the server's word.
- The read is switched on by `ProvidersClient::with_server_facts()` (the daemon does; tests that do not ask never send it).

### 13E.2a The facts are read when the daemon starts

`ProvidersClient::read_facts_at_start` runs once, in a task the daemon spawns after it builds the client; it never delays start-up and never fails it.
- **Which servers**: every enabled provider that speaks chat completions, is not KAgent's own router or a provider marked as one (a router is read after
  a request, section 13E.2), and whose address `server_facts::is_readable` accepts. That is the one rule of `server_facts::read` itself (a loopback IP
  literal or exactly `localhost`; `read` calls the same function), so a provider at any other address, a LAN address too, is never contacted at start.
  A disabled provider is skipped.
- **Which model**: one read per server, for the provider's first enabled model that speaks chat completions (a single server answers for any model; a
  provider with several models on one server reads the others on first use). The request is `GET <root>/props` with NO model name (a single server
  answers the same; a router is never asked for a model, so the read cannot make it load one) and it is kept only when it carries `n_ctx`: a router's own
  answer (window 0) records nothing and the first request reads `/props?model=<id>` as before. Same headers and key as the read on first use
  (`ProvidersClient::learn`), the same timeout (3 s), size cap (1 MiB), no redirect, no proxy and the same bounds on every number. No retry, no timer.
  Before the read the provider goes through `router::ensure_reached`; one that fails it is skipped.
- **A server that is down** at start is not an error: nothing is kept, the next request reads it as before (section 13E.2). What a router
  answers to a bare `/props` is not verified (section 13E.7).
- **A request in the same second** that finds nothing read yet may send its own read as well; the answers are the same and the later one replaces the earlier.

### 13E.2b The time note is said once per turn to a local model

`context.md` section 6.3: the time note comes at the first request of a turn and again after 15 minutes within a turn. A local chat completions server
reuses the start of the previous prompt from its cache, and a note that appears between two tool steps of one turn is a new message inside the prefix
that has to be processed again. For a model whose provider is on this machine (the provider's address passes `local::is_this_machine`) or is KAgent's own
llama.cpp router, and that speaks chat completions (`ProviderStore::is_local_chat`), the note is queued at the first request of a turn only (and, as before,
not twice in the same minute, and when the session has none yet). Within a turn the note repeats at most once an hour (not every 15 minutes). Every other model is byte-identical to before:
`is_local_chat` is not the read rule `is_readable`: it decides the time note only and never sends anything. The daemon sets the check with `Agent::set_local_check`; unset (tests, a caller without one) means no model is local.

### 13E.3 The model's reasoning is kept and sent back where the server wants it

The Qwen4 template of the owner's server renders every earlier assistant message as `<think>REASONING</think>` + text (`preserve_thinking`, on by
default). KAgent sent no reasoning, so each earlier step of a tool loop showed the model an empty think and no reason for its call (one shell call
was repeated 12 times).
- **Kept**: `Reducer` returns what the stream's `reasoning_content` (or `reasoning`) held; the loop stores it as `Message.reasoning` (optional,
  left out of the file when none, so old files load), at most 16,000 characters (the same cut every time, so the prompt prefix stays the same).
  It is stored only when `replayReasoning` is on for the model (a server that does not want it back never has it counted or stored), and what is stored
  is counted only while the model in use has `replayReasoning` on: after a switch to a cloud model it is neither sent nor counted (it stays in the file).
- **The capability** (`ModelConfig.replayReasoning`, default false): `/props` says `chat_template_caps.supports_preserve_reasoning: true` (the read of
  section 13E.2), or the owner sets `replayReasoning` on the model row. OpenAI, Gemini, Anthropic, Ollama, DeepSeek and every unknown server do
  not say it: they are sent no `reasoning_content` (`openai_chat_body_tests`: same body with and without a stored reasoning). Their bodies are unchanged
  for a well-ordered conversation (a golden test with a literal expected JSON, `openai_chat_body_tests.rs`); the role-order rewrite of section 13E.5 applies to
  every chat completions provider.
- **Sent back**: `reasoning_content` on every earlier assistant message that has it, not only the current turn's: the template shows all of them, and a
  prefix that stays the same keeps the server's prompt cache (sending only the current turn's would change the earlier turn's text at every new prompt).
- **Counted**: `context::reasoning_chars` adds `Message.reasoning` (`message_chars`, the context view's Reasoning part, the compaction trigger and the
  budget), only for a model that has `replayReasoning` on (`ModelOptions.replay_reasoning`, set from the model's config at the turn's start;
  `compact/loop_side.rs` leaves the reasoning out of the history it counts when it is off).
- A router's wish is known after its first answer (the model must be loaded before its `/props` is read), so that first answer of a router model
  after a start is stored with its reasoning, but the first request carried none.

### 13E.4 Reasoning levels the server accepts

The catch-all rule offers the levels `disabled` and `enabled` to every model. For chat completions `disabled` sends nothing (the template then thinks at
`high`) and `enabled` sends `reasoning_effort: "enabled"`, a word the Qwen4 template refuses ("Unexpected reasoning effort": it takes `xhigh`, `high`,
`low` and `off`).
- When `/props` lists `chat_template_caps.reasoning_effort_levels` (the owner's: `low`, `high`, `xhigh`; it lists `minimal`, `medium`, `max` as
  rejected), the model's levels are `off` followed by those, and nothing else: the picker never offers `enabled` there. Each name is a short lower-case
  word, at most 8 of them; `off`, `disabled` and `enabled` in the list are ignored. The owner's own `reasoningLevels` on the model row win.
- Every level goes out as it was: `reasoning_effort: <level>`, `off` included (`adapters::reasoning_patch`, unchanged: any level other than `disabled` is
  sent as it is). With no level chosen nothing is sent and the template's default (`high`) stands.
- A server that does not report levels keeps today's behaviour: the levels and the sending of the catch-all rule, unchanged.
- **Not verified**: that this llama.cpp build takes `reasoning_effort: "off"` in the request body and turns thinking off with it (the diagnosis names
  `chat_template_kwargs: {"enable_thinking": false}` as the other possible wire form: no field is guessed, none is sent); where in `/props` the list
  sits (`chat_template_caps` as the diagnosis says, a top-level copy is read too). The owner's check is in `local-models.md` section 13E.7.

### 13E.5 The order of the messages a strict template takes

`adapters/openai_chat_body.rs` builds the message list in one pass (on top of the merge of consecutive user messages, which came first):
- user messages in a row are one (text joined by a blank line, images kept as parts);
- **assistant messages in a row are one**: the texts join with a blank line, the calls follow each other, the reasoning of both goes back as one
  (the voice shape: spoken text, then the same step's call);
- a message with nothing in it is not sent: an assistant message with blank text and no calls, a user message with blank text and no image;
- a user message (a note of the daemon) that arrives between an assistant's calls and their last result **waits and follows the results**, so a call and
  its results are never apart. It is the only thing that moves; nothing else is reordered, and no text, call, result or image is lost;
- a call that never gets a result (an interrupted turn; the loop's history repair removes these before a request, `sanitize_history`) is left as it is,
  and the message that was waiting for it follows at the next assistant message or at the end. The builder never invents a result. In practice the loop's
  `sanitize_history` repairs a call without a result (a synthetic "no result recorded (interrupted)" result, and a real result that follows a note is
  then dropped as an orphan) before the adapter sees the list, so the holding of a note is a second line of defence, not the usual path.
Every chat completions provider gets this list, so its body changes for them in these cases: same-role neighbours are merged and an empty message is
left out (a conversation that is already well ordered is unchanged: the golden test of `openai_chat_body_tests.rs`). Merging two same-role messages and
leaving out an empty one is valid for each of them. Anthropic, Gemini and Ollama's native API have their own builders, untouched.

### 13E.6 Tests

`client/tests_llama.rs` is a fake llama-server on loopback (`/props`, and a chat endpoint that answers a body that breaks a rule of a strict template with
llama.cpp's 500 or 400: roles alternate, no empty assistant message, every tool result matches a call, `reasoning_effort` one of off, low, high,
xhigh, prompt plus output under the window). It carries sequences A (a prompt and notes), B (the voice shape), C (a tool step with reasoning), D
(levels) and E (a history over the window) of the diagnosis; `adapters/openai_chat_body_tests.rs` holds the pure body tests; `compaction.rs` the loop
test of the full window. Fixtures are "from the diagnosis of 2026-12-23, not recorded".

### 13E.7 Not verified (the owner's checks with the real server)

- Whether this llama.cpp build takes `reasoning_effort: "off"` and answers without thinking (send it once from a scratch client and look for an empty
  think), or only `chat_template_kwargs: {"enable_thinking": false}` (section 13E.4).
- Where `/props` carries `reasoning_effort_levels` and `supports_preserve_reasoning` on the real server (section 13E.3, 13E.4: read from
  `chat_template_caps`, a top-level copy of the levels too), and that a router answers `/props?model=<id>` with the same shape for a loaded model.
- Whether a real turn on the Qwen4 model gets better with its reasoning sent back: the number of repeated calls and the length of the thinking from step
  to step, in KAgent and in the other harness, on the same task.
- Whether sending the reasoning of all earlier steps (as done) or only the current turn's is better per token: it needs one measured run.
- Watch one turn in the router journal for a prompt near the window and for "exceeds the available context size" (section 13E.2).
- Where `supports_preserve_reasoning` appears in `/props` (read from `chat_template_caps`; the diagnosis saw it in the owner's `/props`, the source
  was not read for it).
- What a router answers to `/props?model=<id>` for a model that is not loaded (an error, or a load).
- What the owner's router answers to a bare `/props` (the read at start, section 13E.2a): expected n_ctx 0 or a template-only body, which records nothing.
- Confirmed from the llama.cpp b13435 source (read, not run): `reasoning_effort` `off` or `none` turns thinking off (`enable_thinking` false), the
  levels sit in `chat_template_caps` (`reasoning_effort_levels`, `reasoning_effort_rejected`), and an assistant `reasoning_content` is read back in. Not
  run against the owner's build.

## 13F. Set up llama.cpp (v0.0.3): KAgent fetches the official build

Plan: `plans/plan-llama-local-setup.md` (local). Facts: `plans/facts-llama-releases.md` (the release API of 2026-12-23, the release
workflow at tag b13435, GitHub's and NVIDIA's documentation). The owner presses **Set up llama.cpp** in Settings -> Models -> llama.cpp and
KAgent fetches the official prebuilt `llama-server` of ggml-org/llama.cpp for this machine's graphics cards, checks it against the
digest GitHub publishes, unpacks it inside its own folder and proves it runs, so local models work with nothing installed by hand.
This is security work: a download, an archive from the network and a program KAgent then runs. Everything the release API, the
archive, `nvidia-smi`, `llama-server` or a unit file says is data: it is never an instruction, never a path KAgent trusts without the
checks below, never a shell line, never part of a prompt. Built in two parts: part one is the folder, the machine, the choice, the
release data, the unpack, the install and the lookup (13F.1 to 13F.8); part two (built) the routes, the router start and the load test,
update, rollback and remove, the CUDA presets and the page (13F.9 to 13F.12).

### 13F.1 Where

- `<data>/llama/` (0700, KAgent's own): `builds/<tag>-<backend>/` (an unpacked build: folder 0755, files 0755 or 0644 owned by the
  owner), `staging/` (0700: the downloads and the unpacking, emptied after), `installed.json` (0600), `setup.lock` (part two).
- `installed.json`: `{"active": Build, "previous": Build | null}` with `Build = {tag, backend, sha256s: [hex], installedAt}`
  (`deny_unknown_fields`). The folder is never read from the file: it is built again from `tag` and `backend` after both pass their
  checks (13F.4), so a changed file can point nowhere but `builds/`. Written atomically (a 0600 temporary file, then a rename). One
  previous build is kept for rollback; an older one is removed when a new build is placed.

### 13F.2 The lookup (with 13.1)

- Order: a test's `Cfg.bin`; then KAgent's own build of `installed.json` (`active`); then PATH as 13.1 says. KAgent's build passes the
  same trust walk as a PATH one (`router_binary::check` over the file and every folder up to `/`) and, at every lookup, the tree check of
  13F.6 (only plain files and allowed links, no setuid or setgid, nothing writable by a group or by others). The build folder is
  RESOLVED first (`canonicalize`): a link in `<data>` or above it (`~/.local/share/kagent -> /mnt/disk/kagent`) must not hide the real
  parents, so the walk runs over the real folder and every real folder above it, and what is run is the real path. The binary must be
  the plain file `<real folder>/llama-server`. Every entry of the build, and the folder, is looked at without following links and must
  be owned by the owner (the uid of the daemon): a file of another user refuses the build. The sticky bit does not excuse a folder that
  others can write (13.1 refuses a sticky `/tmp` too: that rule is older and pinned by its test). A KAgent build that is
  refused is reported as refused with its reason; the lookup does not fall back to PATH in silence. A damaged `installed.json` (not
  JSON, an unknown field, a bad tag or backend) is no build: the lookup goes on to PATH and the page says the file was not read.
- `runtimes.llamaServer` gains `source`: `"kagent"` (KAgent's build), `"path"` (found on PATH or a test's binary) or `null`.

### 13F.3 The machine (`runtime/detect.rs`; read only)

- Cards: section 8 (`platform::gpu`); an NVIDIA card is also seen in sysfs (`/sys/class/drm/card*/device/vendor` = `0x10de`) when
  `nvidia-smi` does not answer. `nvidia-smi` (both questions: the cards and the driver) is found in the system's folders only
  (`platform::trusted::find`, never `PATH`; one that is not root's counts as none), run with an empty environment, 5 s and at most 64 KB,
  and its text is data for the parsers. The driver: the banner of plain `nvidia-smi`, `Driver Version: <v>` and `CUDA Version:
  <major>.<minor>` (pure parse, `platform::gpu::parse_nvidia_banner`; recorded on this machine on 2026-12-23: `NVIDIA-SMI 580.196.07
  Driver Version: 580.196.07 CUDA Version: 13.0`). A version that is not digits and dots is no version.
- The Vulkan loader: `libvulkan.so.1` in `ldconfig -p` (the system's `ldconfig` through `platform::trusted`, 5 s), else the file in one
  of the usual library folders (`/usr/lib/x86_64-linux-gnu`, `/usr/lib64`, `/usr/lib`, `/lib/x86_64-linux-gnu`, `/lib64`).
- The system's glibc: `getconf GNU_LIBC_VERSION` (through `platform::trusted`, 5 s); no answer or another text is "not known".
- CPU architecture (`x86_64` only in this item), `tar` (the system's, through `platform::trusted`), the free disk of `<data>`.
- **Foreign llama-servers**: every `/proc/<pid>` whose argv[0]'s file name is `llama-server` and that is not KAgent's router (13.4's
  `is_our_router`) or a process below it. A foreign router's own model processes are folded into it (`children`). For each: the pid,
  argv[0] (at most 200 characters, secrets scrubbed), the TCP ports it listens on (its `socket:[inode]` links matched with
  `/proc/net/tcp` and `tcp6`, state `0A`), its systemd unit (the last `*.service` of its `/proc/<pid>/cgroup` line that is not
  `user@<uid>.service`; `user` when the path has `/user@`, else `system`) and the stop command as text: `systemctl --user stop <unit>`
  (and `systemctl --user disable <unit>` to keep it off), `sudo systemctl stop <unit>` for a system unit, `kill <pid>` without one. A
  unit name outside `[A-Za-z0-9:_.@-]` or over 255 bytes is shown as "a unit with an unusual name" and gets no command.
- **Unit files** that start a llama-server: `*.service` in `~/.config/systemd/user`, `/etc/systemd/user` and `/etc/systemd/system` (at
  most 500 files, 64 KB each), an `ExecStart=` whose program (after the prefixes `@-:+!`) has the file name `llama-server`. Shown with
  their name, scope and whether a foreign process runs from them.
- Detection sends no request to a foreign server, never stops, edits or restarts it, and never edits a unit: the owner's router is the
  owner's (13.4). On this machine (2026-12-23) that is `llama-cpp-router.service` on port 8080: shown with `systemctl --user stop
  llama-cpp-router.service`.

### 13F.4 The choice (`runtime/choose.rs`, pure)

| Machine | Build | Why (shown) |
|---|---|---|
| not x86_64 | none, stop | "KAgent sets up llama.cpp on x86_64 only for now; this machine is <arch>" |
| NVIDIA, CUDA >= 12.8, glibc known and older than 2.38, a Vulkan loader | `vulkan-x64` | the CUDA builds need glibc 2.38 and this system has <v> |
| NVIDIA, the driver's CUDA >= 13.5 | `cuda-13.5-x64` and its cudart | the driver supports CUDA <v> |
| NVIDIA, CUDA >= 12.8 (this PC: 13.0) | `cuda-12.8-x64` and its cudart | the driver supports CUDA <v>, older than 13.5 |
| NVIDIA, CUDA older than 12.8, a Vulkan loader | `vulkan-x64` | the driver's CUDA <v> is older than 12.8 |
| NVIDIA card, no answer from `nvidia-smi` | none, stop | "install the NVIDIA driver from your distribution, then press Refresh" |
| AMD card (amdgpu sysfs), a Vulkan loader | `vulkan-x64` | ROCm is not offered (decision 8 of the plan) |
| a Vulkan build wanted, no loader | none, stop | "install your distribution's Vulkan loader (libvulkan1 or vulkan-loader), then press Refresh" |
| no card | `x64` (the CPU build) | no graphics card was found |

The glibc row (2026-12-29): the release's CUDA builds are made on Ubuntu 24.04 and ask for GLIBC_2.38, the CPU and Vulkan builds on Ubuntu
22.04 (the release workflow of b13435; the CUDA need read from its files). On Ubuntu 22.04 (2.35) the CUDA build was fetched, 799 MB, and then
failed its proof.

NVIDIA is decided first on a machine with both. KAgent installs nothing of the system: a missing driver or loader is said in words and
the setup stops. NVIDIA's table (facts 5) gives a driver branch, not a Linux number, for 13.5; `nvidia-smi`'s "CUDA Version" is what
decides.

### 13F.5 The release, as data (`runtime/release.rs`, `runtime/pins.rs`)

- **Names are built, never taken**: the tag must be `^b[0-9]{1,6}$`; the archive is `llama-<tag>-bin-ubuntu-<kind>.tar.gz` with `<kind>`
  `x64`, `vulkan-x64`, `cuda-12.8-x64` or `cuda-13.5-x64`, and the CUDA runtime `cudart-llama-<tag>-bin-ubuntu-cuda-<label>-x64.tar.gz`
  (facts 1a). Their top folders: `llama-<tag>/` and `cudart-llama-<tag>-bin-ubuntu-cuda-<label>-x64/` (facts 3, the workflow's
  `--transform`). The address is built: `https://github.com/ggml-org/llama.cpp/releases/download/<tag>/<name>`; a
  `browser_download_url` of the answer is never used.
- **Pinned default b13435** (`pins.rs`, the build measured here; facts 1a): the four archives and both runtimes with their sizes and
  SHA-256. A newer build (part two) uses the digest of the release API.
- **The API**: `GET https://api.github.com/repos/ggml-org/llama.cpp/releases/tags/<tag>`, answer read up to 1 MiB, no token ever sent.
  Accepted only: `tag_name` equal to the tag asked for, not a draft; an asset whose `name` is exactly the built name; `size` from 1 byte to
  2 GiB; `digest` exactly `sha256:<64 lower-case hex>`. A missing, `null` or other digest REFUSES ("GitHub publishes no SHA-256 for
  <name>: it is not installed"; the documentation types it "string or null", facts 2): there is no "trust on first use". The newest build
  is NOT `/releases/latest` (that is a `v1.2.0` pseudo release with one text file, facts 1d): it is the first tag of `GET
  .../releases?per_page=10` that matches the tag rule and is not a draft (part two). The unauthenticated limit is 60 requests an hour
  (facts 2): one request per tag, never in a loop. A 403 or 429 of GitHub with the limit used up (`x-ratelimit-remaining: 0`, a
  `retry-after`, or a 429) is reported as "GitHub's rate limit is used up, try again later (it resets at <time>)", with the time of
  `x-ratelimit-reset` when the header is there; any other 401 or 403 of GitHub is its plain status. It is never "needs a Hugging Face
  token": no token is ever sent to GitHub. The same 403 of Hugging Face keeps its words.
- **The hosts**: the setup's own client allows exactly `api.github.com`, `github.com` and `release-assets.githubusercontent.com` (the
  redirect host, observed, not documented: facts 2), https on port 443 only, no user name in the address; every redirect hop is admitted
  again; anything else is refused. The downloads of the group `llama` go through this client (the downloader of section 11: resume, the
  free-space check, the SHA-256 before the file is put in place).

### 13F.6 The guarded unpack (`runtime/unpack.rs`)

The archive's inner listing is in no primary source. **Observed on this machine on 2026-12-23, not documented** (`ls -la` of the owner's
copy of `llama-b13435-bin-ubuntu-cuda-12.8-x64`, unpacked by hand with `--strip-components=1`): 72 entries, one level deep, no
subfolder: `LICENSE` (1078 B), programs (`llama-server` 30872 B, `llama-cli`, `llama-bench`, `ggml-rpc-server`, ...), libraries
(`libggml-cuda.so` 243582864 B, `libggml-cpu-<variant>.so`, `libllama-server-impl.so`, ...) and links with a bare target in the same
folder: `libggml.so -> libggml.so.1 -> libggml.so.1.3.0`, the same shape for `libggml-base`, `libllama`, `libllama-common`, `libmtmd`.
(Three more links there, `libcudart.so.12 -> ../cudart-b13435/...`, were made by hand and are not in the archive.) The cudart archive
holds 3 plain files by the workflow (`cp -L`, facts 3), not checked against an archive.

- **One open file**: each archive is opened ONCE (`runtime/archive.rs`: not through a link, a plain file) and its SHA-256 is computed
  from that open file (13F.7 step 1). `tar` is never given the path: both passes (`-tvz -f -` and `-xz -f -`) read a pipe that is fed
  from the same open file, and every byte that goes through the pipe is hashed again; a pass whose digest or length is not the checked
  one fails ("the archive changed while it was read"). So a file swapped at the path after the check is never read, and a change in
  place of the open file is caught. (The hashing reads the file through `pread`, so the passes share no offset.)
- **Listing first**: the system `tar -tvz` (60 s, 1 MiB) and every line checked before anything is written:
  - the kinds: a regular file, a symbolic link, and the one top folder; a hard link, a character or block device, a FIFO, a socket or
    any other folder is refused;
  - every name is `<top>/` or `<top>/<name>`: one level, `<name>` only of `A-Z a-z 0-9 . _ + -`, not `.` or `..`, at most 255 bytes; an
    absolute name, a `..`, an entry outside the top folder, a duplicate name: refused;
  - a link's target is a bare name of the same rule (no `/`, not `.` or `..`) that the same archive holds; following targets inside the
    archive ends at a regular file after at most 3 links (2 observed); a loop, a missing target, an absolute or `..` target: refused;
  - no setuid, setgid or sticky bit (`s`, `S`, `t`, `T` in the mode);
  - at most 500 entries and 3 GiB of files (the sizes of the listing).
- **Room first**: after every archive is listed and before anything is written, the sum of the listed sizes plus a margin of 256 MB
  must fit in the free space of the disk of `staging/` (`df`, as the downloader asks); too little is refused in plain words naming both
  numbers ("there is not enough room on the disk: the archives unpack to about <n> MB (with a margin of 256 MB) and <m> MB is free;
  nothing was unpacked"), with nothing written and the verified archives kept for a retry. A disk that cannot be asked does not refuse.
- **Unpack**: into a fresh folder `staging/<tag>-<backend>.unpacking/` made with mode 0700 (an old one is removed first, a link there is
  removed and never followed), `tar -xz -f - -C <folder> --strip-components=1 --no-same-owner --no-same-permissions` (the archive on its input), the main
  archive first, then the cudart archive into the SAME folder (the binary finds the runtime through its own folder, `$ORIGIN`, facts 3;
  no hand-made links). A name of the second archive that the folder already holds refuses it.
- **Then the tree is checked again** (the listing could lie): a walk with `symlink_metadata` (never following a link): exactly the
  names, kinds and link targets of the listings and nothing else, no folder, no setuid, setgid or sticky bit, the same caps. Every file
  gets mode `& 0o755`; the folder 0755.
- **Any refusal removes the whole unpacking folder**: a refused archive leaves nothing. Each refusal has its own test.

### 13F.7 Install and prove (`runtime/install.rs`, `runtime/prove.rs`)

In this order; a step that fails stops the rest:
1. The archives are in `staging/` under their built names. SHA-256 of each again (off the request thread), equal to the pin or the
   API's digest; a mismatch deletes the file ("<name> did not match its published SHA-256 and was deleted").
2. The guarded unpack (13F.6).
3. `<folder>/llama-server` is a regular file (not a link); the trust walk of 13.1 over it and every folder up to `/`. A build that fails
   any check before this point is NEVER run.
4. `llama-server --version` (10 s, stdout and stderr together, 64 KB, the environment below): it must name the tag's number as
   `version: <N>` or `build <N>`. Its format is not recorded: anything else refuses ("this llama-server says it is not build <N>").
5. `llama-server --list-devices` (10 s, the same limits): at least one device of the backend (`CUDA<n>` for a CUDA build, `Vulkan<n>`
   for Vulkan; the CPU build needs none), read with 13.3's parser. Recorded on this machine (plan 1.2 step 5): `CUDA0: NVIDIA GeForce RTX
   3060 (11909 MiB, 11673 MiB free)`. A `ggml_cuda_init: failed` line with no CUDA device says "CUDA did not start: the driver may need a
   reboot (look for Xid in `journalctl -k`)", as observed on this machine before a reboot (plan 1.2 step 5). What the program prints is
   data: cut to 200 characters, scrubbed (`kagent_core::secrets::scrub`), never logged raw.
6. The swap, by rename only: a build of the same name is renamed aside to `builds/<tag>-<backend>.old` (it is NEVER removed before the
   new one is in place), the unpacked and proven folder is renamed to `builds/<tag>-<backend>/`, `installed.json` is written (the old
   `active` becomes `previous`, an older `previous` folder is removed), then `.old` and the staged archives are deleted. Any failure
   after the first rename renames the old build back. States a crash can leave: (1) only `<name>`: the old build, or the new one after
   the swap; (2) `<name>.old` and no `<name>` (a crash between the renames); (3) both (a crash after the swap). At start-up (the
   done hook's connect) `recover` renames a lone `.old` back (2), removes an `.old` next to its `<name>` (3), and removes every
   `staging/*.unpacking`; the verified archives in `staging/` stay for a retry. Unpacking and proof happen in `staging/`, on the same
   file system as `builds/`, so every rename is atomic.

**How a question is run** (`prove::run_args`; the proof's `--version` and `--list-devices` and the router's `--help` probe, all of them):
the current folder is the folder of the binary itself (the checked build folder, or for a PATH binary its own folder), never the
daemon's working folder. Reason: llama.cpp's ggml loads `libggml-<backend>-*.so` from the executable's folder AND from the current
folder, and the daemon's working folder is a source checkout that coding agents and file tools write to; a planted library there would run
as the owner, outside the permission engine. The environment is cleared and then only the router's allow list (`coders::env::ALLOW`; no
`LD_*`, `GGML_*` or `LLAMA_ARG_*`, nothing of KAgent's) plus `TERM=dumb`; no input; its own process group, and after the timeout the
whole group is killed, not only the direct child; the output is read up to a cap (64 KB per stream for the proof, 1 MiB for `--help`).
Not built now, for part two: the proof inside the sandbox for helper programs (`kagent_core::sandbox`, as whisper and Piper), with the
build folder read-only and the GPU device nodes bound; it needs the device list per backend and a load test on real hardware, so it is
a part of its own.

On a failure in steps 4 or 5 the verified archives stay in `staging/` (a retry after a reboot needs no new download); on 1 to 3 they are
deleted. The unpacking folder is removed on every failure.

**Who starts it**: only the owner's click (part two, 13F.9). Part one has no route, tool, settings key or command that starts a
download or an install: the install runs when every download of one setup (group `llama`, the archive and, for CUDA, its runtime) has
finished and passed its checksum (the downloads' done hook, as OCR's), and only the owner's apply (part two) creates such a download.
Before installing a tag that is not pinned, the hook reads the release (13F.5) again and requires the same digest.

The hook installs only what a **recorded plan** names (`State.plan`: `{tag, backend, sha256s}`): the row's tag and backend are the plan's,
its SHA-256 is one of the plan's, its file is `staging/<name>`, every archive of the setup is there, and the digests of the release (the
pins, or the API read again) equal the plan's. The plan is used once. Without a plan (part one never records one) a finished row of the
group `llama` does nothing. A row of another group never reaches the hook. Tests cover each guard.

### 13F.8 The page's view in part one (read only)

`runtimes.llamaServer` of `GET /api/local-models` gains `source` (13F.2), `foreign` (13F.3: `[{pid, program, ports, unit, scope,
children, stop}]`), `units` (`[{unit, scope, running}]`), and `setup`: `{phase: "idle" | "installing" | "failed", error, build: {tag,
backend} | null, plan}`. `plan` is shown when no llama-server is found: `{backend, why, stop, tag, assets: [{name, sizeMb}],
diskNeededMb, diskFreeMb}` from the choice (13F.4) and the pins (13F.5); `stop` is the sentence when the setup cannot go on. Reading it
starts nothing, sends no request and never reaches GitHub.

### 13F.9 Part two: the routes (owner only)

Every route is on the owner-token router only (`server.rs`, the API table; `runtime/http.rs`). The click that starts a change
(`SetupClick`, made only in `http.rs`, as stage D's `OwnerClick`) is a parameter of `setup_apply`, `setup_rollback` and `setup_remove`.

- `GET /api/local-models/runtime`: the machine as the choice sees it (`facts`), the choice (`backend`, `why`, or `stop`), the installed
  `active` and `previous` build, `source` and `path` of the program in use, `folder`, `phase` (`idle`, `downloading`, `installing`,
  `failed`), `error` (why, while the phase is `failed`), the last `report`, the foreign servers (13F.3) each with `vramMb` (the memory it and its children hold: ONE question,
  `nvidia-smi --query-compute-apps=pid,used_memory` through `platform::gpu::nvidia_smi`, null when it is not answered) and the unit files.
  Nothing is started, stopped or sent to a foreign server.
- `GET /api/local-models/runtime/setup?tag=` (the dry run): no `tag` is the pinned build (`b13435`, read from nothing), `tag=newest` the
  first non-draft build tag of `GET /repos/ggml-org/llama.cpp/releases?per_page=10` (`release::newest`), any other value must be `b` and
  up to six digits (400 otherwise); an unpinned tag reads its release from GitHub (one request). The answer: `tag`, `pinned`,
  `digestNote` ("digest from GitHub, not pinned by KAgent" for an unpinned tag), `backend`, `why`, `stop` (a sentence when the setup
  cannot go on: no driver, no loader, no `tar`, too little room; then `planId` is null), `assets` (name, size, `sizeMb`, `sha256`),
  `host` (`github.com`), `folder`, `staging`, `diskNeededMb` (3 times the archives) and `diskFreeMb`, `writes`, `foreign` with
  `foreignNote` (each foreign server carries `vramMb`, computed by the SAME function as the view: `machine::foreign_view`), `foreignHeldMb`,
  `graphicsFreeMb` (fresh machine facts through the hardware seam, never the request) and `loadTestNote` (words, null when no foreign server
  holds memory: which server holds how much, that KAgent leaves it alone, that the install completes and that the load test is skipped
  when its model needs more than the free memory), `active`, and `planId`: the SHA-256 of the tag, the backend, each archive's name, size and digest, and the folder (not of
  the foreign list: a pid that changes does not change the plan). The dry run remembers the plan (at most 8: `{planId, tag}`) and writes
  nothing.
- `POST /api/local-models/runtime/setup {planId, routerAtStart}` (`deny_unknown_fields`: any other field is a 400): 202. The tag is the
  one the dry run remembered for that id (409 "that plan is not one KAgent showed" for an unknown id); the backend is chosen again on
  fresh facts; the archives' sizes and digests are the pins or the release API read again; the id of that plan must equal the request's
  (409 "the plan changed"). The busy check, the lookup of the offered plan, `setup.lock` and a flag (`State.applying`) are ONE step with no
  await between them: a second click (a double click, a second tab) gets 409 "already running" with nothing changed, and the first one's
  plan and downloads go on. `setup.lock` (`create_new`) holds `{pid, start}` (the start time is field 22 of `/proc/<pid>/stat`, the helper
  of the migration's lock `migrate::journal`); a lock of this process, of a process that is gone, of a pid that now has another start time,
  or an old one without a start time is taken over; a live other process's refuses with 409. Start-up recovery (`recover_setup`: a build set
  aside is put back, `*.unpacking` removed, a stale lock removed) runs in `server::serve` AFTER the port is bound, as the migration's does,
  and does nothing while the lock is held by a live other process: a second daemon on the same data folder that cannot bind changes nothing.
  Then the plan is recorded in
  `State.plan` and the tick in `State.finish`, and one download per archive is started into `staging/` (the group `llama`, the built
  address, the pinned or API digest). An archive a failed proof left in `staging/` is not downloaded again (its digest is checked by the
  install). The apply is the ONLY place that starts a download of the group; the downloads' done hook (13F.7) installs exactly the
  recorded plan, once, and the install ends by releasing the lock.
- **The end of a setup** (`runtime/finish.rs`), after a successful install: KAgent's own router is started with the new build (the
  lookup checks the build again, 13F.12 condition 3), `--help` is probed by that start (13.1), and the load test of stage D runs one
  token on the smallest chat model of the router's presets, then lets it go; a library with no chat model says "no model in the library
  yet: the router was not tried with one" (`skipped`). When another llama-server holds graphics memory and the free memory (fresh, summed
  over the cards) is less than the model's file, the test is `skipped` with that reason ("a llama-server that is not KAgent's holds N GB ...
  the load test needs about M GB, so it was not run"): the model is never loaded next to the foreign server in silence, and the install
  itself still completes. The page shows the same numbers and the stop command as text BEFORE the click; KAgent never runs the command. A router of KAgent's that runs when the install finishes is stopped and started
  again from the NEW build, also the first time (when it ran a `llama-server` found on PATH and no KAgent build was recorded yet): the
  router and the load test of the report always speak about the build just installed. A router the setup started only for the test is
  stopped again unless it ran before or the owner ticked `routerAtStart`. `models.routerAtStart` is turned on, through the owner's settings
  path (a protected key), only when the owner ticked it AND the router started from the new build AND the load test passed or was skipped
  for a stated reason (no model in the library, graphics memory held by another server, see below); when the start or the load test failed
  the setting stays as it was and the report's `note` says so in words. What the router or the build printed is scrubbed, one line, at most 300 characters. A router that cannot start does
  not undo the install: the build is in place and the report says `router: failed` with the reason. `report` is `{build, router: {state,
  why?}, loadTest: {result: passed|failed|skipped, model, why}, routerAtStart, note}`.
- **Update** is the same apply of a newer plan (`tag=newest` or a tag): KAgent's own router is stopped first (a router that runs a program
  must not have its files swapped; a running local chat ends, which the confirmation says), the install swaps by rename (13F.7 step 6),
  and the router starts again as above. A failed install leaves the old build in place and starts the router again.
- `POST /api/local-models/runtime/rollback`: 200 `{active, previous}`. The previous build's folder passes the trust walk and the tree rule
  and `--version` is run on it BEFORE anything stops (a failure changes nothing and the router keeps running); then KAgent's router
  stops, `installed.json` is rewritten atomically with `active` and `previous` swapped, the build that became active is checked again
  (a failure puts the record back), and the router starts again when it ran before. 409 when there is no previous build or a setup runs.
- `DELETE /api/local-models/runtime`: 204. 409 while a setup runs, or when `<data>/llama` is itself a link. KAgent's router stops, then
  `builds/`, `staging/`, `installed.json` and `installed.json.tmp` under `<data>/llama/` are removed (`remove_dir_all` and `remove_file`,
  which never follow a link: a link inside is removed, not what it points to). PATH binaries, the owner's unit and models, a foreign
  llama-server and everything outside `<data>/llama/` are never touched.
- The event `llamaSetupChanged` (no fields) says to read the view again; the page also reads the downloads' rows (group `llama`) for the
  progress.
- Owner only: no tool, settings key, `/api/agent/*` or MCP route reaches these routes or the core functions (a registry test reads the
  sources, and the route walk probes each route with no token, an agent token and a run token). A second walk (`tests_callers.rs`, in the
  style of `tests_reach.rs`) finds every function built into the daemon that calls `start_url_download`, however it names the group, and
  fails on any but `setup_apply` and OCR's own installer (group `ocr`, its own constant).

### 13F.10 Tests (fakes and temporary folders only; no network, no real llama-server, no real GPU)

Detect (recorded `nvidia-smi` banner, no driver, AMD only, `ldconfig -p`, a fake `/proc` with a foreign llama-server, its port and unit,
KAgent's router and its child not foreign, unit files); choose (the table); release (a good answer, hostile tags, a missing, null and
malformed digest, 3 GiB, a hostile `browser_download_url` ignored, a 2 MiB answer, the hosts); unpack (the observed shape with links, each
refusal of 13F.6 with its own archive made by the system `tar`, a lying listing caught by the walk, nothing left behind); install (a fake
build in an archive served by a fake release host on loopback through the real downloader, a fake `llama-server` written by
`kagent_core::testkit::write_program` that answers `--version` and `--list-devices`; a wrong sum, a wrong build number, the CUDA failure
text, a refused build that is never run (it writes a marker file if it ever runs), the installed build found before PATH, a group-writable
build folder refused). Archive contents in the tests are built from 13F.6's observation and marked "observed on this machine on
2026-12-23, not documented".
Part two (`runtime/tests_apply.rs`, `tests_start.rs`, `tests_manage.rs`): the dry run writes nothing (a snapshot of the data folder), a pinned
and an unpinned tag, the newest tag; the apply body refuses every field but `planId` and `routerAtStart`, an id nobody was shown, a plan
whose machine changed; a full setup through the real downloader against a fake host with a hostile `browser_download_url` (the built
address is fetched), the plan used once, a replayed row installing nothing, the lock (a live other process, a dead one), the tick;
the router running in the build's folder with no loader variable, a build tampered with after the install refused at every start and
never run (a group-writable file, a planted link, a setuid file, a folder others can write); a library with no model, a build whose
help has no `--models-preset`; update, rollback (also to a build that fails its check) and remove with a real foreign process this
test starts and ends, a PATH program, a unit file, a model file and a link out of `builds/` that must all stay; the registry test of
condition 7 and the walk of `tests_callers.rs` (every caller of `start_url_download`). Second review (`tests_start.rs`, `tests_graphics.rs`,
`tests_lock.rs`, `tests_guards.rs`): a router that ran a PATH program before the first install restarted from the new build; the tick
only after a router that started and a load test that did not fail (each case); the dry run's `vramMb` for a foreign server (a made-up
`/proc` and a fixed `nvidia-smi` text) and the load test skipped when the free memory is short; start-up recovery under a live other
daemon's lock, after a dead one's, and only after the bind; two applies at once; the unit path of the router start with a FAKE
`systemd-run` (the arguments, and one that others can write refused); the CUDA flags of Qwen4 in a CUDA build and not in a Vulkan one; a
release that changed after the plan was shown; a REAL foreign process (own process group, writes down every signal) alive and untouched
after setup, update, rollback and remove; a build folder that is a link.

### 13F.11 Not verified (the owner's checklist)

- The real archives' listing (only the unpacked copy was seen), and that the real b13435 archives pass the guarded unpack.
- The real `--version` text (13F.7 step 4 fails closed on another format).
- The setup on this PC after `systemctl --user stop llama-cpp-router.service`: the plan names `cuda-12.8-x64`, the digests match the pins,
  `--list-devices` shows CUDA0 and CUDA1, the router loads Qwen4 and answers.
- A Vulkan-only or AMD machine choosing and loading the Vulkan build.
- That `release-assets.githubusercontent.com` stays the redirect host (observed once, not documented).
- That the system `tar` is GNU tar: the listing is read in GNU's long format. With bsdtar the format differs and every archive refuses
  (the setup fails closed, nothing is unpacked).
- That the real archives pass the listing rules (one top folder, no subfolder, at most 3 link hops): the listing was never recorded.
- The real `--version` text, and whether `--help` loads backends under some `LLAMA_ARG_*` variable (the environment is cleared, so it
  cannot be set from here).
- The proof inside a sandbox (below) and every part of the setup against real hardware.
- Part two on this PC: after `systemctl --user stop llama-cpp-router.service`, the dry run names `cuda-12.8-x64` and the digests match the
  pins; the setup ends with the load test passed; `--list-devices` of KAgent's build shows CUDA0 and CUDA1; Qwen4 answers at about 85
  tokens per second on a quiet machine; whether the router passes the key to its children (`ps -eo args | grep llama-server`); after a
  reboot KAgent's router is up with `routerAtStart` and the old unit stays disabled; Remove leaves `bench-llama/` and the unit file as
  they were. The page was checked by the UI suite against a mock, not on a real daemon.
- That `nvidia-smi --query-compute-apps` prints `pid, used_memory` as documented (no sample was recorded), and that a router's children
  are found by their parent pid in `/proc/<pid>/stat`.
- The speed of `batch-size 2048`, `ubatch-size 256` and `spec-type draft-mtp` on a machine other than the one measured (two RTX 3060,
  CUDA 12.8); and that every Qwen4 file offers the MTP heads the option needs.
- Update while a local chat runs: the router stops and the chat ends (the confirmation says so; not tried with a real turn).
- The memory a foreign server holds on the owner's PC (`--query-compute-apps` and the parent pid), the load test skipped next to it, and
  the free memory the cards report while it runs (only fakes: a made-up `/proc`, a fixed text, fixed cards).
- That the router started behind the real `systemd-run --user --scope` keeps its working folder and arguments (only a fake `systemd-run`
  was run); and Qwen4 on a Vulkan build with the flags it had before (batch sizes and MTP are off there; only the CUDA numbers were measured
  for them).
- `real_bin != real_dir/llama-server` in `check_build` has no test: after the plain-file check it can only differ if the folder is swapped
  between two system calls, which a test cannot make happen on purpose.
- An owner's edit of the router's presets file is not kept (the file is written whole at every router start, 13.2); nothing was built to
  protect one.

### 13F.12 Conditions part two must keep (the security review of part one)

1. **One entry point.** Only the owner-click `POST .../runtime/setup` creates a download of the group `llama`. It takes `setup.lock` and
   records `State.plan` (`{tag, backend, sha256s}` of the approved `planId`). The hook installs only when the finished rows equal that
   record and clears it after; a row, tag or backend the record does not name is ignored. Test: a row of the group made without a plan
   installs nothing (exists, in `runtime/tests_review.rs`).
2. **No tag, backend, name, URL, digest or path from the request body** except `planId` and `routerAtStart`. The backend comes from
   `choose()` on fresh facts. The "newer build" listing goes through `valid_tag` and the same `parse_release`.
3. **Router start** runs `own_build()` (the walk, the tree check) at every start, right before the spawn. The current folder stays a
   KAgent-owned folder that holds no `.so`, and the environment allow list stays; never add `LD_LIBRARY_PATH`, `GGML_BACKEND_PATH` or
   `LLAMA_ARG_*`.
4. **Update and rollback**: stop KAgent's router first (only the one whose arguments name KAgent's presets), swap by rename, rewrite
   `installed.json` atomically, run the trust walk and the tree check on the build that becomes active before the router starts.
   Rollback proves `--version` of the build it switches to. Remove deletes only `<data>/llama/{builds,staging,installed.json}` with
   `remove_any` (never following a link), and never PATH, the owner's unit or `bench-llama/`.
5. **Never stop, signal, query or reconfigure a foreign server.** The VRAM query is `nvidia-smi --query-compute-apps` (through
   `platform::gpu::nvidia_smi`, the trusted path) and nothing else.
6. **A pin table for every tag KAgent ships as its default.** If the owner may pick a tag that is not pinned, the page says "digest from
   GitHub, not pinned by KAgent".
7. **Every route on the owner-token router only**, in the route walk, with a registry test that no tool or agent route reaches setup,
   update, rollback or remove.

Built and tested (each by name; the ones marked * were proved by removing the guard and watching the test fail): 1* `only_the_owners_apply_makes_a_download_and_the_hook_installs_exactly_that_plan_once` and `the_hook_does_nothing_unless_a_recorded_plan_names_the_row_and_the_file_is_in_staging`; 2* `the_request_carries_only_the_plan_id_and_the_tick_and_the_backend_is_chosen_again`; 3* `the_router_runs_in_its_builds_folder_with_no_loader_variable` and `a_build_changed_after_the_install_is_refused_at_every_start_and_never_run`; 4* `an_update_stops_kagents_router_first_...`, `a_rollback_proves_the_earlier_build_...`, `a_rollback_to_a_build_that_fails_its_check_...`, `remove_refuses_a_linked_folder_and_a_running_setup`, and `remove_deletes_only_the_builds_...` (a link inside is removed, never followed: `remove_dir_all` does not follow links, so no removal of a guard exists to try); 5 the foreign process in the update, rollback and remove tests stays alive (and `tests_detect.rs`); 6 `the_default_tag_is_pinned_and_any_other_says_its_digest_is_githubs`; 7* `only_the_owners_routes_make_the_click_and_nothing_else_reaches_setup_update_rollback_or_remove` and the route walk.

Second review round (2026-12-23), each guard proved by removing it and watching its test fail: the install-time comparison of the release with
the plan (`tests_guards::a_release_that_changed_after_the_plan_was_shown_installs_nothing`); `nvidia-smi`'s empty environment
(`platform::gpu::tests::a_question_to_a_program_has_an_empty_environment_a_cap_and_a_timeout`, which counts the variables the program gets);
the start-up lock handling (`tests_lock::start_up_changes_nothing_under_a_live_other_daemons_lock_and_recovers_after_a_dead_one` and
`the_setup_lock_is_taken_over_when_it_is_stale_and_refused_when_a_live_process_holds_it`); the one-step apply
(`tests_lock::two_applies_at_once_start_one_setup_and_the_second_changes_nothing`); the load test standing back and the tick after a failed
router or test (`tests_graphics`, `tests_start::router_at_start_is_turned_on_only_after_...`); the CUDA flags gated by the backend
(three tests of `tests_catalog.rs`); the link as a build folder (`tests_guards`). Condition 5 against a process that detection really sees:
`tests_guards::a_foreign_server_that_detection_sees_is_alive_and_gets_nothing_through_setup_update_rollback_and_remove` (the test's last step sends the
process a signal and sees it written down, so an empty log means nothing came). Not provable by removal: the equality of the resolved binary
with `<folder>/llama-server` in `check_build` (see 13F.11).

For part two, not built now: the proof (`--version`, `--list-devices`) inside the sandbox for helper programs (`kagent_core::sandbox`, as
whisper and Piper): the build folder read-only, no network, no home folder, the GPU device nodes bound. Reason it waits: it needs the list
of device nodes per backend (NVIDIA, Vulkan/DRI) and a load test on real hardware, which a fake cannot give. Until then the proof runs
as the owner, in the build folder, with the environment of 13F.7.

## 13G. The speed probe: why 61 or 36 tokens per second (v0.0.3, stage I; the owner runs it)

The same `llama-server` command gave about 61 tokens per second on a quiet machine and about 36 while other programs ran
(`plans/llama-cpp-measurements.md`, "LOAD WARNING"; `nice` was not the cause). `scripts/llama-probe.py` (with `llama_probe_sys.py` and
`llama_probe_test.py` beside it) records labelled runs and names the condition that goes with the slow state. Nothing in KAgent uses it.

What a run does: it sends 3 short completions (`POST /completion`, a fixed harmless prompt, at most 256 tokens, temperature 0, seed 42, no prompt
cache) to the address the owner gives, and records around them: both `nvidia-smi` queries (`--query-gpu`: utilisation, memory, clocks, pstate,
temperature, power, PCIe link, throttle reasons; `--query-compute-apps`: which process holds how much video memory; a card that is not NVIDIA is
"not measured"), the video memory that no compute process accounts for (the compositor and a browser's video decode do not show in the compute
list), CPU governor, frequencies, energy preference and boost, the platform power profile if readable, load average, the top CPU users over the run
(from `/proc`, the compositor named), temperatures, swap in and out (`/proc/vmstat`) and the speed the server itself reports (`timings`).
It reads only `/proc`, `/sys` and those two queries, needs no root, and changes, starts and stops nothing. It talks only to an `http` address on
this machine (127.x.x.x, `::1`, `localhost`), with no proxy and no redirect. An API key, if the server needs one, comes from the variable
`LLAMA_PROBE_API_KEY` and is never printed or stored. The output is `plans/facts-llama-speed.md` (local, not committed; `--out` changes it): one
section per run with a JSON block, and a report between two markers at the top.

The owner's steps (the server is started by the owner, as for the measurements, one command that is not changed between runs):

1. `python3 scripts/llama-probe.py --conditions` prints the list of conditions to turn on and off, one at a time.
2. First run, on a quiet machine (no build, no gate, no video, nothing else on the cards):
   `python3 -I scripts/llama-probe.py --server http://127.0.0.1:8080 --label quiet`
3. Turn ONE condition on (for example a video in the browser) and run again with its name:
   `python3 -I scripts/llama-probe.py --server http://127.0.0.1:8080 --label browser-video`
   Turn it off, wait until the GPU is idle, then the next condition. A change of a server flag is a restart by the owner and a `--note "-sm row"`.
4. `python3 -I scripts/llama-probe.py --report` compares the labels against `quiet` (the median of all repeats and their spread) and prints the facts
   of the baseline and of the slowest label. It names the condition with the largest effect and the numbers. When the largest effect is below
   5 percent, or within the spread of a label, it says that no condition is named; the answer is then to repeat the runs.
5. Turn the named condition off again and check that the speed comes back; only then is it the cause. The setting that avoids it goes into the
   TODO item "I" and, if it is a server flag, into the catalog entry's flags.

Tests: `python3 -I scripts/llama-probe.py --self-test` (throwaway fake server on 127.0.0.1 port 0, fake `/proc` and `/sys` trees, `nvidia-smi` text
written from NVIDIA's documentation format, not recorded). Not verified: a real run; the exact columns of the owner's driver (the throttle field is
dropped when the driver does not know it); that the speed switch is one of the listed conditions.

## 13H. The owner's Strata server (v0.0.3)

Strata (github.com/Niko1221/Strata) is a separate program the owner installs and starts (`strata launch`). It runs large mixture-of-experts
models on a small graphics card by keeping a part of them in RAM, and answers the OpenAI chat completions API. KAgent does not
install or update it. It is its client (13H.1) and, on the owner's click, runs its own command to control its services (13H.2).

### 13H.1 The server as a provider

- **Template `strata`** "Strata (local)" in Add provider: chat completions, base URL `http://127.0.0.1:8080/v1` (the port `strata launch` takes by
  default). The form shows the address, which can be changed, and an optional key.
- **Found** (`runtime/strata.rs`, `runtimes.strata` of `GET /api/local-models`): `{installed, version, state, url, wantsKey, provider, text}`.
  A server is a Python process whose arguments are `-m serve.server`, or the file `serve/server.py` of a path with `strata` in it, with `--config`.
  Its address comes from the socket it listens on, never from its arguments. `version` is the first line of
  `<data home>/strata/terminal/current/VERSION` (`$XDG_DATA_HOME`, else `~/.local/share`): the Terminal's version, not the release's.
  `state`: `running` (a process with a port), `noPort` (a process that still loads, or belongs to another user), `stopped` (installed, no
  process), `notInstalled`. `wantsKey`: the arguments carry `--api-key`; its value is never kept, shown or logged.
  Strata's desktop app installed without the Terminal reads as `notInstalled` while no server of it runs.
- **Nothing is sent** to find this out. The page `strata` (Settings, Models, Strata) offers **Use this server** when a server runs, wants no key and is
  no provider yet: the click adds the provider (template `strata`, its `url`) and reads its model list, the first request it gets.
- **The window** comes from its `/props` as for any server on this machine (13E.2). It is not a router (13.6): it has one model, loaded at its start.
- **Thinking levels**: `off`, `low`, `high`, `xhigh` (a rule of the template). Without it the catch-all levels would send `enabled`, a word Strata
  refuses. When `/props` lists levels, those win (13E.4).

### 13H.2 Its services: start, stop, free the memory, add a file

A **service** is a saved profile of Strata: one model with its window and port. KAgent writes none of Strata's files. It runs
`<data home>/strata/terminal/current/bin/strata`, only when the owner or root alone can change it (the lookup of 13.1), with the coders'
environment allow list, no input, no shell, each value one argument, a time limit and at most 1 MiB kept per stream. A start runs in a scope of its own, so it
outlives the daemon. Owner's clicks only: no tool and no route of `/api/agent/*` reaches them. From a phone every action needs a Step-up.

- `GET /api/local-models/strata`: `{services: [{id, name, model, context, port, missing, state, url}], op: {what, service, running, error} | null}`,
  from `strata profile list`, the run config each profile names, and `strata launch --status`. `url` is always `http://127.0.0.1:<port>`, never an
  address the command names. `missing`: model files of the run config that are gone; the service cannot start and its model is switched off
  (never deleted) in the provider of that address.
- `POST /api/local-models/strata/start {service}`: 202, `strata runtime start`; the page asks for the state every 3 s. 409 while another
  service runs (they share the graphics card), a file is missing, or another action runs. Only an id of the list reaches the command.
- `.../stop {service}`: 204, `strata runtime stop`. `.../restart {service}`: 202, a stop and a start.
- `.../free {service}`: 204, `POST /v1/unload?wait=10` on its own port: the model leaves RAM and the card, the server stays and loads it again
  at the next request.
- `.../plan {path, name, context}`: 200 `{service, title, port, downloadGb, text}` from `strata launch --model-path ... --plan`: nothing changes. `path`
  is an existing `.gguf` or `.strata` file or a folder; the first free port from 8080 to 8099 that no service has.
- `.../add {path, name, context, downloadGb}`: 202, the same without `--plan`. A model can need a file Strata fetches, so `downloadGb` must be the
  size the owner was shown (409 otherwise). It listens on this machine only.
- Not offered: removing a service or a model file (Strata has its own screens), and Strata's official downloads.

## 14. Measured speed (M3)

After the first real answer of a model of the library (the usage module tells the library of every counted
answer: provider and model), the daemon runs ONE short generation on the model that has just answered, which is
loaded and warm (Ollama `POST /api/generate`, 64 tokens, `eval_count` and `eval_duration`; the router of section 13
`POST <root>/v1/chat/completions` with the model's id, 64 tokens, not streamed, `timings.predicted_per_second` of the answer), and records
`{tokensPerSecond, memoryMb, at}` for the file in `<data>/models/measured.json` (`memoryMb` is the model's resident size from Ollama's
`GET /api/ps` `size`; for the router it is `null`: its per-model memory field is not documented). The row then shows "12.4 tokens/s, 8.1 GB in memory (measured 2026-11-29)" in place
of "speed: not measured yet". The estimates of the plan are never shown. `measured.json` is
rewritten, not appended, and a later measurement of the same file replaces the earlier one. Only a file of the
library that is registered with Ollama (or a preset of the router) and has no measurement is measured, once at a time; a model that is not
from the library never is. "Measure speed" on a row (`POST /api/local-models/library/measure {path}`) does it now.

## 15. The page (M1 to M3)

Under the Machine card (cards, models folder, runtimes): the **Models folder** card (`models-folder.md` section 9) and a **Library** card (files in the folder and
added from disk, with Register / Unregister / Load / Unload (the router, section 13.7) / Delete and Add from disk); a **Find
models** card (search box, sort, hits, "Open" for the dialog); **My list** (section 12), the
verified note (once), and the shipped groups of section 4 unchanged. The dialog is a `Dialog` (wide)
with the repository facts, the card text, the files table and the buttons Download (the chosen file;
disabled with the reason), Add to my list, Open on the Hub (a link). Downloads show on the file's row and
in a "Downloads" card with progress, Pause, Resume and Cancel. `ui-settings.md` section 13 lists the files.

## 16. Tests

No network: a fake Hub on loopback serves the recorded answers (`hub/fixtures/`, marked "recorded"
with the date, trimmed) and a small fake file with `Range` support; a fake Ollama (`fake.rs`, extended
with `/api/create`, `/api/ps`); a fake router (`fake_router.rs`: a program written with `testkit::write_program` that prints the
documented `--help` and the assumed `--list-devices` lines, and a loopback HTTP fake that speaks `/health`, `/models`, `/models/load`,
`/models/unload`, a chat request that blocks while its model loads, a 500 `proxy error` then success, the 400 of an unknown model and
the 401 without the key). Pinned: the `nvidia-smi` samples (one, two, mixed cards; AMD; none) and the
placement table; the GGUF parser on a hand-made fixture and on a truncated one; the folder
layout against `..`; free space refused before the first byte; an interrupted and resumed download has
the right checksum; a wrong checksum is refused and the file deleted; a restart leaves rows `paused`; a
gated repository asks for a token and the token is in no answer and no log; the card text is inert
(no tool output, no prompt); no tool starts a download and `models.dir` is a protected key; the Modelfile
text; the presets file per case (the Qwen4 section byte for byte), the cards matched in the swapped order, the router's command line (no
key, loopback), the key file's mode, a restart that waits for a request in flight, the crash limit, TERM then KILL, the client's
wait, status line, retry (at the address reached again) and unknown model (a 404 is not one); every caller of a provider's address reaching
it first (a walk of the source, `tests_reach.rs`), the placeholder address never dialled; the binary refused when others can change it;
the port proven to be the child's before the key is used; a new key per start; a leftover recognised exactly; stable preset ids; the
characters a preset refuses; a restart that waited not cutting a request; the key never in a stderr line shown; `llama-server` not
installed; gated (`KAGENT_IT=1` and the binary on PATH): the real router
with two real models (a switch, a request during a load, a killed model process, no process left after shutdown); measured speed replaces
"not measured yet". Web: `scripts/test-local-models-web.py` (dark and light) on the mock.

## 17. The verification of the owner's list (2026-11-29)

The owner's paste of 2026-11-28 (plan section 5) was looked up on the Hub with 35 unauthenticated GET requests
to `https://huggingface.co/api/...` (search by name, then `?blobs=true` for the repository found; never a weight
file). Rules: a name matches when its tokens are all in the repository id; where the paste names an author, that
author's repository; otherwise the most downloaded match. A file is recommended for "one 12 GB card" when
`size + 10 %` fits `12288 - 1024` MB, and for "two 12 GB cards" when it fits `2 x (12288 - 1024)` MB; the
largest such file that is not full precision and not one part of a split set. Sizes are in GiB.

| Plan entry | Repository found | Licence | File for one 12 GB card | File for two 12 GB cards |
|---|---|---|---|---|
| C. Gemma 4 12B QAT Heretic | `mradermacher/gemma-4-12B-it-qat-q4_0-unquantized-uncensored-heretic-v3-i1-GGUF` | apache-2.0 | `gemma-4-12B-it-qat-q4_0-unquantized-uncensored-heretic-v3.i1-Q4_1.gguf`, 7.1 GiB | `gemma-4-12B-it-qat-q4_0-unquantized-uncensored-heretic-v3.i1-Q4_1.gguf` (same file), 7.1 GiB |
| D. Llama 3.1 8B Abliterated | `mradermacher/Llama-3.1-8B-Instruct-abliterated-bf16-public-i1-GGUF` | llama3.1 | `Llama-3.1-8B-Instruct-abliterated-bf16-public.i1-Q6_K.gguf`, 6.1 GiB | `Llama-3.1-8B-Instruct-abliterated-bf16-public.i1-Q6_K.gguf` (same file), 6.1 GiB |
| E. GLM-4.7-Flash abliterated 12GB quants | `cognitivers/GLM-4.7-Flash-abliterated-12GB-GGUF` | mit | none fits | `GLM-4.7-Flash-abliterated.Q4_K-SPLIT.gguf`, 16.9 GiB |
| F. Qwen3-VL-8B-GLM-4.7-Flash-Heretic | `mradermacher/Qwen3-VL-8B-GLM-4.7-Flash-Heretic-Uncensored-Thinking-GGUF` | apache-2.0 | `Qwen3-VL-8B-GLM-4.7-Flash-Heretic-Uncensored-Thinking.Q8_0.gguf`, 8.1 GiB | `Qwen3-VL-8B-GLM-4.7-Flash-Heretic-Uncensored-Thinking.Q8_0.gguf` (same file), 8.1 GiB |
| G. Gemma 4 26B-A4B (mradermacher) | `mradermacher/gemma-4-26B-A4B-it-ultra-uncensored-heretic-i1-GGUF` | apache-2.0 | `gemma-4-26B-A4B-it-ultra-uncensored-heretic.i1-Q2_K_S.gguf`, 9.9 GiB | `gemma-4-26B-A4B-it-ultra-uncensored-heretic.i1-Q5_K_M.gguf`, 17.8 GiB |
| H. Qwen3-Coder-30B-A3B-IT-Heretic (TitleOS) | `TitleOS/Qwen3-Coder-30B-A3B-IT-Heretic-Q5_K_S-GGUF` | apache-2.0 | none fits | `qwen3-coder-30b-a3b-it-heretic-q5_k_s.gguf`, 19.6 GiB |
| I. Huihui-Qwen3.8-27B-abliterated-GGUF | `huihui-ai/Huihui-Qwen3.8-27B-abliterated-GGUF` | apache-2.0 | `Huihui-Qwen3.8-27B-abliterated-Swift-1.5-GSQ-RCO-IQ3_XXS-mtp.gguf`, 9.7 GiB | `Huihui-Qwen3.8-27B-abliterated-Q4_K_L.gguf`, 19.5 GiB |
| J. Gemma 4 31B Heretic | `mradermacher/gemma-4-31B-it-ARA-heretic-GGUF` | apache-2.0 | none fits | `gemma-4-31B-it-ARA-heretic.Q5_K_S.gguf`, 19.8 GiB |
| K. Gemma 4 26B-A4B Heretic/QAT | `llmfan46/gemma-4-26B-A4B-it-ultra-uncensored-heretic-GGUF` | apache-2.0 | none fits | `gemma-4-26B-A4B-it-ultra-uncensored-heretic-Q5_K_M.gguf`, 17.8 GiB |
| L. Dolphin-Mistral 24B | `bartowski/cognitivecomputations_Dolphin-Mistral-24B-Venice-Edition-GGUF` | apache-2.0 | `cognitivecomputations_Dolphin-Mistral-24B-Venice-Edition-IQ3_M.gguf`, 9.9 GiB | `cognitivecomputations_Dolphin-Mistral-24B-Venice-Edition-Q6_K_L.gguf`, 18.3 GiB |
| M. huihui_ai/glm-4.7-flash-abliterated | `mradermacher/Huihui-GLM-4.7-Flash-abliterated-GGUF` | mit | none fits | `Huihui-GLM-4.7-Flash-abliterated.Q5_K_M.gguf`, 19.8 GiB |

**Not found under this name** (nothing is guessed; they are not in `config/model-picks.seed.json`):

- A. "Gemma 4 Abliterated 9B": searched `gemma-4-9b-abliterated` (GGUF): the hits were Gemma 2 9B only.
- B. "Qwen 3.6 14B Abliterated Q4_K_M" (`richardyoung/qwen3-14b-abliterated` is an Ollama name): searched
  `qwen3-14b-abliterated`: the Hub has Qwen3-14B abliterated (`bartowski/huihui-ai_Qwen3-14B-abliterated-GGUF`,
  `mradermacher/Qwen3-14B-abliterated-GGUF` and others), a different name from "Qwen 3.6"; not taken for it.

**Found, not added**: the four that the paste lists as not fitting this machine exist on the Hub:
`unsloth/Qwen3-Coder-Next-GGUF` (its smallest quantisation set is 17.6 GiB, which would fit two 12 GB cards, so
"does not fit" is not confirmed for it), `bartowski/ArliAI_GLM-4.5-Air-Derestricted-GGUF`, `unsloth/GLM-5.3-GGUF`
(smallest set 201.8 GiB) and `unsloth/DeepSeek-V4.1-Flash-1017-GGUF` (sizes of the sets not worked out). Their
files are split sets, which this version does not download, so they are not suggestions.

Where the paste named a repository on Ollama (`mannix/llama3.1-8b-abliterated`, `huihui_ai/glm-4.7-flash-abliterated`)
the Hub's repository of the same name is taken (D, M); the choice among several matches is the owner's to confirm.
The speed and score claims of the paste are not copied: a row says "speed: not measured yet".

## 18. A model trained here (v0.0.3, `training.md` sections 11 and 12)

A model the Training page made is kept as a file under `models.dir/trained/<name>-v<N>/<name>-v<N>.gguf`, with `adapter/` and `trained.json` next to it; the library scan finds it
like any other file (depth 3), and `GET /api/local-models/library` gives its row `trained: {name, version, label, teacher, student, run, samples, scores, offered, trainedAt}`
(null for every other file), which the page shows as "trained here" with its teacher, student, counts and scores. It is registered with the runtime (`register_ollama`, under
`kagent/<name>-v<N>`) for the evaluation, and stays registered only when it beats its base by the rule of `training.md` section 12; otherwise it is unregistered and the file stays.

