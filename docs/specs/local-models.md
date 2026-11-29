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

## 4. The page (Settings -> Local models; `ui-settings.md`: under Basics, after Models)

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
  (`df -Pk`, as section 3) and a field to change it. A folder that does not exist is created at
  the first download, never earlier.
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
    one row with `parts: 4`, the sum as its size, **not downloadable in this version**: the row says
    "split into 4 parts: download them with another tool and use Add from disk"). One row is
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
- **Ollama** (`register.rs`): a downloaded or added GGUF is registered with `POST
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

## 13. A llama.cpp server on demand (M3)

- Needed for what Ollama cannot do: part of a model in RAM with the experts of a sparse model on the
  processor (`offload`), and an exact split across cards (`allCards`).
- `runtimes.llamaServer` of `GET /api/local-models`: `{installed, path, version, options}`; found
  with `kagent_core::tools::xdg::which("llama-server")` (PATH only). Not installed: the page says
  "llama.cpp's llama-server is not installed. Install it from your distribution or build it from
  github.com/ggml-org/llama.cpp, then press Refresh. KAgent installs nothing." and a model that needs
  it offers no Start; nothing else changes.
- `options`: each option the arguments need is **probed** against `llama-server --help` of the
  installed version (as the coders' adapters probe theirs); an option the help does not mention is
  left out and the row says which ("this llama-server has no --n-cpu-moe: the experts cannot be put
  on the processor").
- **Arguments** (`llama_args.rs`, a pure function `args(model, plan, port, probed) -> Vec<String>`,
  tested). The names are **from documentation** (llama.cpp `tools/server/README.md`, read 2026-11-29 from
  memory of its documented options, to be checked against the installed `--help` by the probe):
  `-m <file>`, `--host 127.0.0.1`, `--port <p>`, `-c <ctx>` (`--ctx-size`), `-ngl <n>` (`--n-gpu-layers`;
  `999` or `all` when everything fits), `--n-cpu-moe <n>` (`-ncmoe`: the experts of the first n layers stay
  on the processor), `--tensor-split a,b` (`-ts`: the share of each card, proportional to its free
  memory), `--split-mode layer` (`-sm`), `--main-gpu 0` (`-mg`), `--no-webui`, `-a <alias>`
  (`--alias`), `--jinja` when the header has a chat template, `--parallel 1` (`-np`). Never `--api-key` on
  the command line (it shows in the process list); the loopback port and the allow-listed environment are the protection.
- **Process** (`llama_server.rs`): in its own systemd scope and process group (`coders.md` section 2:
  `coders::env::command`, `coders::runner::{spawn, kill}`), with the allow-listed environment of
  `coders::env::build` (no KAgent variable, no key, no token), on `127.0.0.1` and a free port, stderr
  kept for the failure's words (last 2000 characters). Ready when `GET /health` answers 200 (up to
  120 s; a process that exits first is a failure with its stderr). One server at a time per model, at
  most 1 in total in this version (starting another stops the first).
- **Provider**: a started server is offered as a model of an OpenAI-compatible local provider
  `llama.cpp (KAgent)` (template `custom`, base `http://127.0.0.1:<port>/v1`, no key), created at the
  first start that gets an answer; its base URL is rewritten at every start (the port changes) and its model row is
  the alias (the file's name as for Ollama), with the roles of the header. It is not made the Brain or anything
  else. A stopped server leaves its row: a call to it fails until it is started again.
- **On demand** means on the owner's click on the file (`POST /api/local-models/library/serve {path, offload?}`): the
  daemon does not start a server because a request names the model (that would put a start inside the provider
  call; left for later). `offload: true` is the page's switch of section 8.
- **Stop**: when idle (no slot busy for `settings.models.idleMinutes`, 1 to 240, default 10; checked every 30 s through
  `GET /slots`; a server that cannot answer it is judged by its CPU time not moving), by the owner
  (`POST/DELETE /api/local-models/library/serve {path}`), and at daemon shutdown (TERM to the
  group, KILL after 2 s). A daemon that crashed leaves a run record `<data>/models/servers.json`;
  at the next start a recorded pid that still is a `llama-server` of ours is stopped.
- Where a model needs the server and it is not installed, or Ollama is not running, the row says
  which is missing and the other runtime is offered when it can do the job.

## 14. Measured speed (M3)

After the first real answer of a model of the library (the usage module tells the library of every counted
answer: provider and model), the daemon runs ONE short generation on the model that has just answered, which is
loaded and warm (Ollama `POST /api/generate`, 64 tokens, `eval_count` and `eval_duration`; llama.cpp
`POST /completion`, `timings.predicted_per_second`), and records `{tokensPerSecond, memoryMb, at}` for the file in `<data>/models/measured.json`
(`memoryMb` is the model's resident size from Ollama's `GET /api/ps` `size`, or the server
process's RSS). The row then shows "12.4 tokens/s, 8.1 GB in memory (measured 2026-11-29)" in place
of "speed: not measured yet". The estimates of the plan are never shown. `measured.json` is
rewritten, not appended, and a later measurement of the same file replaces the earlier one. Only a file of the
library that is registered (or served) and has no measurement is measured, once at a time; a model that is not
from the library never is. "Measure speed" on a row (`POST /api/local-models/library/measure {path}`) does it now.

## 15. The page (M1 to M3)

Under the Machine card (cards, models folder, runtimes): a **Library** card (files in the folder and
added from disk, with Register / Unregister / Start / Stop / Delete and Add from disk); a **Find
models** card (search box, sort, hits, "Open" for the dialog); **My list** (section 12), the
verified note (once), and the shipped groups of section 4 unchanged. The dialog is a `Dialog` (wide)
with the repository facts, the card text, the files table and the buttons Download (the chosen file;
disabled with the reason), Add to my list, Open on the Hub (a link). Downloads show on the file's row and
in a "Downloads" card with progress, Pause, Resume and Cancel. `ui-settings.md` section 13 lists the files.

## 16. Tests

No network: a fake Hub on loopback serves the recorded answers (`hub/fixtures/`, marked "recorded"
with the date, trimmed) and a small fake file with `Range` support; a fake Ollama (`fake.rs`, extended
with `/api/create`, `/api/ps`); a fake `llama-server` (a shell script that prints the documented
`--help` and stays up). Pinned: the `nvidia-smi` samples (one, two, mixed cards; AMD; none) and the
placement table; the GGUF parser on a hand-made fixture and on a truncated one; the folder
layout against `..`; free space refused before the first byte; an interrupted and resumed download has
the right checksum; a wrong checksum is refused and the file deleted; a restart leaves rows `paused`; a
gated repository asks for a token and the token is in no answer and no log; the card text is inert
(no tool output, no prompt); no tool starts a download and `models.dir` is a protected key; the Modelfile
text; the `llama-server` argument list per case; `llama-server` not installed; measured speed replaces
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

