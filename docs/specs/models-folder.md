# The models folder (v0.0.3, security work)

One folder holds every model file KAgent loads, downloads or keeps: the setting `models.dir`. The owner points it at another disk
(the owner's own machine: `/run/media/<user>/root2/models`). **No model file is ever loaded, downloaded or written outside it**, and
when it is not available nothing is loaded and nothing is downloaded: KAgent never falls back to the default folder.

Plan and reasons: `plans/plan-models-folder.md` (git-ignored). Built in parts; sections say which part builds them.

## 1. The setting and its checks

- Key `models.dir` (`settings.models.dir`, string; `config.md` section 22). Empty means the default `~/models`. Its meaning: THE
  models folder, the only place KAgent loads, downloads and keeps model files.
- A protected key: the `settings` tool refuses it (`settings_tool/keys.rs`), an agent token gets 403 on the owner's routes, no tool,
  workflow, hook, Telegram command or model changes it. Hand-editing `settings.json` is the owner's too (section 2: an unpinned path).
- Text rules (`ModelsSection::validate`): absolute or `~/...`, no `..` or `.` part, no NUL or line break, at most 4096 bytes; a
  trailing `/` is trimmed.
- Refused values (pure, `kagent_core::models_folder::refuse`), with the reason in the error:
  - `/`; `~` itself; the home folder itself and every folder above it;
  - `/tmp`, `/var/tmp`, `/dev/shm` and anything under them (RAM or shared with every user);
  - `/usr`, `/etc`, `/bin`, `/sbin`, `/lib`, `/lib32`, `/lib64`, `/libx32`, `/boot`, `/proc`, `/sys`, `/dev`, `/var`, `/opt`, `/srv`,
    `/root` and anything under them;
  - `/run` and anything under it, EXCEPT a folder under `/run/media/<user>/` (the desktop's mounts; `<user>` is the daemon's user);
  - KAgent's own folders (`<config>`, `<data>`): inside them, or a folder above them;
  - KAgent's source checkout (`kagent_core::tools::privinfo::source_dir`) and anything inside it;
  - the deny list of the sandbox grants under the home (`~/.ssh`, `~/.config`, `~/.gnupg`, ...; `kagent_core::sandbox::grants`).
- **Saving and loading differ.** A SAVE (`PATCH`/`PUT` of the settings that names `models.dir`) is refused with the sentence of the
  refused value. LOADING a settings file that already holds one (a hand edit, a value that was fine in an older version) succeeds: only
  the shape of the field is checked then (`ModelsSection::validate_shape`), and the folder's state is `unsafe` with the same sentence
  (section 2), so no model is loaded, nothing is downloaded, the page shows the message and everything else in KAgent works. A change of
  another setting still saves while the file holds such a value. `ModelsRoot::open` and `first_sight` re-check the refused values on
  every use, so a value that got into the file by hand is refused at use too.
- Live checks at the owner's save (part 7, the route): the folder EXISTS (KAgent never creates a folder the owner typed: on an
  unmounted disk that would make it on the wrong disk), is a folder after resolving links, passes the trust rule (section 6).
- The default `~/models` is the only folder KAgent creates: mode 0700, only when the home folder exists, at the first write that
  needs it.

## 2. The pin and the four states

At the owner's save, and at the first sight of an existing folder (an upgrade, or a hand-edited path), KAgent writes
`<data>/models/root.json` (0600):
`{"schemaVersion": 2, "path": "<as configured, ~ expanded>", "real": "<canonical>", "dev": N, "ino": N, "pinnedAt": "<RFC 3339>", "marker": "<32 hex>"}`
A `root.json` whose `path` is another folder does not count (the setting changed by hand): the new folder is pinned at first sight,
only if it exists and passes section 6. Re-pinning a `changed` folder is the owner's click (part 7).

The state, computed on every use (no timer, no polling):

| State | When |
|---|---|
| `ready` | the folder exists, its mark equals the pin's (a pin without a mark: `(dev, ino)` of what the path opens equals the pin), the trust rule passes (the folder and every folder above it) |
| `missing` | nothing at the path (the disk is not mounted: the mount point is gone) |
| `changed` | something is at the path but it is not the pinned folder: another `(dev, ino)` (an empty folder made at the mount point, another disk, the folder replaced by a link to elsewhere), or not a folder |
| `unsafe` | the trust rule fails on the folder (the sentence names the `chmod` that fixes it), or the path is one of the refused values of section 1 (the sentence says which) |

Not `ready` refuses everything with one sentence: **"The models folder <path> is not available (<reason>): no model is loaded and
nothing is downloaded."** Reasons: `missing` "nothing is there: is its disk mounted?", `changed` "it is not the folder you chose",
`unsafe` the trust rule's sentence. **Never a fallback**: `models_dir()` keeps answering the configured path; no code path uses
`~/models` when a configured folder is not ready.

**The folder's mark** (fix round, S1; schema 2). A device number is reused per slot and the root of a fresh file system often has the
same inode, so `(dev, ino)` alone can take another disk at the same path for the pinned folder. The pin therefore also holds `marker`:
32 random hex characters written once (0600, never over an existing name, never through a link) in `<root>/kagent/.folder-id`
(`kagent_core::models_folder::marker`). With a mark in the pin, the folder is the pinned one exactly when the file read through the held
root (no link followed) holds that mark: a remount of the same disk with another device number stays `ready` without a re-pin, and a
folder without the mark or with another one is `changed` even when its numbers match. A pin of schema 1 (no mark) is judged by its
numbers; it gets the folder's mark at the next write into the folder that matched them, never at an open that found another folder. The
mark is written at the first write into the folder (a look makes nothing in it) and at the owner's re-pin; a mark already in a folder
(one KAgent used before) is recorded as it is at the first sight. The Move never moves a previous folder's mark. Not built: the file system UUID (from `/proc/self/mountinfo`
or `blkid`) beside the mark, and a re-pin card that shows the mark, the device, the label and the count of KAgent's files and sends back
the identity it showed (see the round's report).

**The default is made once** (fix round, S13). `~/models` is made only at its very first use (no pin of it yet). Once a pin of it
exists, a missing `~/models` is `missing` (an unmounted home, a folder removed by hand): never made again and pinned anew silently.

**A setting that does not read** (fix round, S12). A `settings.models` section that does not parse makes the folder `unsafe` ("the
setting models does not read (...): fix it in Settings -> Models -> Local models"), never the default `~/models`.

**The router is asked again at every access** (fix round, M2). An idle model of the router sleeps and closes its file, so the disk can be
unmounted, remounted or swapped while the router runs with presets that name paths under the mount point. `ensure_router` therefore asks
the folder (`models_root_to_write`, which makes only the default and only at its first use) at EVERY call, also while the router runs, and
every way a model gets loaded goes through it: a conversation's request (`ProviderStore::reach`), the owner's Load, a speed measurement,
the vision and screen looks, the training's evaluation (`router_serve`). When the folder is not `ready`, KAgent stops ITS OWN router (its
child, by the pid it started; never another `llama-server`, never the owner's service) and the request ends with the sentence above; the
router's `error` carries it for the page. Back `ready` (the same pinned folder mounted again) the next request starts it as usual; another
folder at the path stays `changed`. No timer checks the folder (footprint: nothing polls): it is checked at use.

## 3. The guard: `kagent_core::models_folder`

`crates/kagent-core/src/models_folder/` (kagent-core: the Disk page in `kagent-core/src/health/cleanup` needs the same rules). It holds
no settings, only paths.

- `ModelsRoot::open(path, pin, owner, places) -> Result<ModelsRoot, Unavailable>`: the state of section 2 (`places` are what the refused values of section 1 compare with). The open root holds a handle of the
  folder it checked.
- `ModelsRoot::admit(path, Want::File | Want::Folder) -> Result<Admitted, Refused>`: the ONE check before a model file is read, handed
  to a runtime or written into a preset:
  - `path` absolute, no `..` or `.` part, written under the root (the configured path or its canonical one); a relative path is refused;
  - links: the path is resolved; a link (also the last part) is allowed only when what it points at, resolved, is still inside the
    root (a link inside the root to elsewhere in it passes; a link to `/home/...` does not);
  - the resolved path is then walked FROM THE ROOT'S HELD HANDLE, one name at a time, relative to the folder opened before
    (`/proc/self/fd/<n>/<name>`): each name is `lstat`ed (it must not be a link now), checked by the trust rule, opened, and the
    `(dev, ino)` of what was opened must equal what was checked. A swap of any folder between the resolve and the walk is refused;
  - the last part is a regular file (`Want::File`) or a folder (`Want::Folder`);
  - at the end the root's path must still open the pinned folder;
  - answers `Admitted { real, dev, ino, own, handle }`: the REAL path is what goes into a preset or an argument, and the open `handle`
    is what the daemon itself reads.
- `ModelsRoot::destination(path) -> Result<PathBuf, Refused>`: the ONE check before a model file is written: the same text rules;
  every folder from the root down to the file's folder is walked from the held handle; a missing folder is created (0700) relative to
  the folder above it, and only below the root; no part may be a link; an existing last part must be a regular file. The root itself is
  never created here.
- `ModelsRoot::own(rel)`: `<root>/kagent/<rel>` through `destination` (part 4 moves KAgent's writes there).
- Errors carry the path, never a secret.

**What remains between the check and the use** (said so, not hidden): a path handed to another program by name (`llama-server` reads
`presets.ini` and opens the model when it loads it, minutes or hours after the presets were written; a write by path after
`destination`) can be redirected only by changing a folder inside the root between the check and that open. Every folder from the
root down passed the trust rule, so only the owner's user (or root) can do that; a program running as the owner (an agent's shell
command) is the remaining actor. The daemon's own reads go through the held handle and have no window.

### Call sites (part 3)

Every function that hands a model path to a runtime or writes a model file calls the guard, or is on a list of the walk test
(`crates/kagentd/src/local_models/tests_models_reach.rs`) with its reason:

1. The router's presets: every `model` and `mmproj` is admitted before `presets::write`; a refused file is a note "not in the
   presets: <why>". `start_router` refuses with the sentence when the root is not ready.
2. Load, measure and the load tests take preset ids, so only admitted paths reach them ("through presets").
3. The library (`found`): the folder's files and the added paths, each admitted; an added path outside is never offered
   ("outside the models folder: not used"). **Add from disk** accepts only a path inside the folder ("only files inside the models
   folder <root> are used").
4. Ollama Register: only an admitted file.
5. Every write: a new Hub download (single and split) is refused with the sentence when the root is not ready; a queued row waits
   ("waiting for the models folder") and starts at the next pump after the folder is back; the transfer writes only where
   `destination` allows; the link of a checked shard, the migration's targets (the migration never creates the models folder).
6. Speech, OCR and the trainer keep their model files in the folder (section 11): no exceptions are left on the walk test.

### The llama.cpp router finds nothing but the presets (fix round, M1)

llama.cpp's router has three sources of models: its cache (`LLAMA_CACHE`, else the Hugging Face cache, else `~/.cache`), `--models-dir`
and `--models-preset` (its README); it lists and autoloads by name whatever it finds there, and `POST /models` downloads a model into
the cache. KAgent's router gets ONLY the presets of admitted files:

- **An empty cache of its own.** The child's environment is the allow list of `coders::env` with `XDG_CACHE_HOME` at a second private folder (below), and with
  `LLAMA_CACHE`, `HF_HUB_CACHE` and `HF_HOME` all set to `<data>/models/router-no-cache` (made 0700 by the daemon, never the user's cache).
  At every start that folder must be a real folder (not a link) that holds no file at any depth; else the router does not start
  ("<folder> holds files: KAgent's router keeps no cache there; remove them"). Nothing in KAgent writes there.
  **A second folder for an unknown lookup** (follow-up A). `XDG_CACHE_HOME` of the child is `<data>/models/router-xdg` (made 0700), so a
  lookup of llama.cpp that none of the three variables covers lands there and never in the owner's `~/.cache` (`HOME` stays for the
  graphics drivers). Before each start the folder must be a real folder with no model file at any depth: a file with a model's
  extension (`gguf`, `ggml`, `bin`, `safetensors`, `onnx`, `pt`, `pth`, `ckpt`, `incomplete`, `part`, `etag`), a Hugging Face layout
  (`models--*`, `blobs`, `snapshots`), a file of 64 MiB or more, or a link refuses the start with a sentence ("<folder> holds a model
  file (<path>)"). Other small files are tolerated: a driver's shader cache, or a file llama-server writes by itself, must not refuse
  every start after the first. [U] not confirmed on the real build: whether llama-server writes anything there at all. `--models-dir` is never
  passed, nor any `LLAMA_ARG_*` or `HF_*` variable of the daemon's own environment (the allow list keeps them out).
- **`--offline`** ("forces use of cache, prevents network access", `--help` of b13435) is passed when the installed build's help shows
  it; a build without it starts without it and the page notes "this llama-server has no --offline: the router could reach the network
  for a model it does not have" (the empty cache and the id check below still hold, so nothing outside the folder is found).
- **The daemon refuses an id that is not a preset** before any request with that id leaves: every request that turns a model of
  KAgent's router provider into an address (`ProviderStore::reach`: chat, completions, embeddings, the vision and screen looks, the
  market and image calls) asks the daemon's hook `LocalRouter::admits(id)` after the router runs, and an id that is not one of the
  presets the running router was started with is refused: "<id> is not a model of KAgent's router: only files of the models folder are
  served (Settings -> Models -> Local models)". The owner's Load (`POST /models/load`) and Unload take only such ids too, and "Fetch models" of
  that provider keeps only preset ids, so an id the router found elsewhere never becomes a row.
- **The router's endpoints KAgent calls** are exactly `GET /models`, `POST /models/load` and `POST /models/unload?wait=1` (and the
  OpenAI routes under `/v1` through the providers): never `POST /models` (download) or `DELETE /models`. A source test lists them.
- [U] not confirmed on a real build: whether a router started with `--models-preset` still lists the cache at all (the README does not
  say a preset turns the cache off); whether `--offline` changes how presets load; whether this build reads another cache variable than
  `LLAMA_CACHE`, `HF_HUB_CACHE`, `HF_HOME`, `XDG_CACHE_HOME` (those four names are in `libllama-common.so` of b13579, read with
  `strings`, never run); `HOME` stays in the environment for the graphics drivers, so a fallback below `~/.cache` that ignores all three
  variables would still be possible.

The walk's markers (a function that hands a model path to a runtime or writes a model file): `presets::write(`, `Opt::Model`,
`Opt::Mmproj`, `modelfile(`, `LITEPARSE_MODEL_DIR`, `"HF_HOME"`, `Ready {`, `dest_path(`, `catalog::dests(`, `hard_link(`,
`create_dir_all(`, and the strings `"LITEPARSE_MODEL_DIR"`, `"HF_HOME"`, `"TESSDATA_PREFIX"`, `"LLAMA_CACHE"`; guards: `.admit(`, `models_root(`,
`models_root_to_write(`, `models_root_to_queue(`, `.destination(`, `.own(`.

## 4. Layout in a shared folder (part 4)

KAgent writes ONLY under `<root>/kagent/`; everything else under the root is FOREIGN: read and used in place, never written, moved,
deleted or offered to the trash.

```
<root>/kagent/hf/<author>/<repo>/<file>        Hub downloads (a Hub author named "trained" cannot collide with the next lines)
<root>/kagent/from-ollama/<slug>/<slug>.gguf   the Ollama migration (stage D)
<root>/kagent/trained/<name>-v<N>/             trained students (with their `trained.json`)
<root>/kagent/speech/whisper/ggml-<m>.bin      whisper models (section 11)
<root>/kagent/speech/piper/<voice>/            Piper voices
<root>/kagent/ocr/models/ocria-nano/           the OCR model package (LITEPARSE_MODEL_DIR is <root>/kagent/ocr/models)
<root>/kagent/ocr/tessdata/                    KAgent's Tesseract language data
<root>/kagent/hf-cache/                        the trainer's HF_HOME (its base models)
```

Records, the router's files, the prompt cache and all PROGRAMS (llama.cpp builds, the OCR helper, the Python environment) stay in `<data>`.
`ModelsRoot::destination` REFUSES a path that is not under `<root>/kagent/` ("KAgent writes only under ..."), so no write of a model
file can land in another program's folder, whatever the caller built. `dest_path` builds the new layout and is the only place a Hub
file is looked for. An install made before it (`<root>/<author>/<repo>/<file>`, `<root>/from-ollama`, `<root>/trained`) is brought under
`kagent/` by the Move (section 8.1). Until it is moved, a file of the old layout that KAgent's records name is **not loaded**: the
library lists it under `notInLayout` ("not in the folder's layout: Move brings it under kagent/") and never offers it to the router.
(Part 4 had a temporary lookup, `LocalModels::placed_dest`, that found such files; part 8 removed it, and the walk test forbids it.)

**The walk** (`kagent_core::models_folder::scan`, used by the library and the Disk page): `kagent/hf`, `kagent/from-ollama` and
`kagent/trained` are KAgent's; every other entry of the root is another program's. Regular files only, never through a link, hidden names
skipped, three folder levels below a base, at most 20,000 directory entries and 2 seconds per scan: a cut scan says "the folder was
searched in part: N entries read" (`searchedInPart` of the library view). Names found are untrusted data: never interpreted, never put into
a command line unescaped, shown escaped.

**"KAgent made it" is recorded, never guessed.** A file is KAgent's (`Source::Downloaded`) when: it lies under `<root>/kagent/`; or a row
of `<data>/models/shards.json` names its path with the size and modification time it was recorded with (`origin`: `download`, `link` or
`migrate`; a row written before the field is a `download`, since only checked downloads and links were recorded), the migration's
targets being recorded there as `migrate`; or a `trained.json` sits beside it. A file at a recorded place whose size or time changed
since is not KAgent's. Everything else is `Source::Foreign`. Remove (`delete_file`), the catalog's Remove and the Disk page act only on
KAgent's files; after a removal only the empty folders under `<root>/kagent/` go.

On the Disk page (`health/cleanup/own_models.rs`) another program's files and folders are listed with their size as list-only
"belongs to another program (<folder>)", never as trash items; the remover refuses them again at execution, and KAgent's own folder is
never one item. `Keep::own_files` carries the recorded old-layout files (read from `shards.json`, never written).

## 6. The trust rule for a shared folder

A model file and every folder from the models root down to it must be owned by the owner's user or root and writable by nobody else
(group write only by the owner's PRIVATE group, `kagent_core::fsperm`, the same rule as programs). Why, although a model is data: a
GGUF carries a chat template llama.cpp renders with `--jinja`, and its parser has had memory-safety bugs; a file another local user can
replace is a way into the router and into the model's instructions. Programs keep their full walk from `/`.

**The folders above the root** (fix round, S2). Paths go to llama-server, whisper and tesseract by name and those programs open them
later, so every folder above the root's canonical path is checked at each open: owned by the owner's user or root, and writable by
nobody else unless its sticky bit is set (then nobody else can rename or remove what is in it, as in `/tmp`). Otherwise the folder is
`unsafe` with the sentence naming the folder above and its `chmod`.

**Files a program opens by name** (fix round, S4). Admitting a folder does not admit what is in it, so before the folder is handed to a
program every file KAgent's record names in it is admitted too (`Want::File`): the OCR package and the language data as the pins name
them (`ocr/locations.rs` `models_root`), every file of a speech choice (the Piper voice's `.onnx.json` beside its `.onnx`). A link in
the folder that points out of it fails there, before the program runs.

**The Disk page** (fix round, S11) lists the models group from the PINNED folder only (`disk_cleanup_api.rs`): a folder that is not
`ready` (another disk at the path) lists nothing of it, so its `kagent/` files are never offered as KAgent's own.

Known gap (not built): a POSIX ACL entry that grants another user write shows in the group bits only as the mask; with a private group
it is accepted. Detecting it needs `getxattr` (no `libc` dependency today).

## 7. No duplication (part 6)

**Identity.** Two files are the same when they have the Hub's size AND the Hub's SHA-256, read from the bytes of the file. Never the name,
never the size alone (a file of the same size and another hash is a different file and is downloaded).

Before a byte of a Hub file is fetched (one file, and each shard of a set), `LocalModels::link_existing` (`local_models/dedupe.rs`) asks the
folder, in this order, and stops at the first match:

1. The lookup `<data>/models/shards.json` (`link_checked`): a row with that hash and size whose file is still as recorded (size and time)
   and passes the guard; its hash is read AGAIN just before the link.
2. A bounded search of the folder (the scan of section 4: 20,000 entries, 2 seconds) for regular `.gguf` files of EXACTLY that size, that
   the lookup holds no usable row of: each admitted by the guard, read whole once (at most 6 per start), and recorded with its hash. The
   file must have the same size and time after it was read. A file recorded as another program's has `origin: foreign`; a file under
   `<root>/kagent/` without a row is recorded as KAgent's own download. A row is trusted only while the file's size and time hold; a file
   that changed is read again.

A match is HARD linked to the destination (`<root>/kagent/hf/...`, through `destination`): 0 bytes are fetched, the other program's file is
not touched, and KAgent's Remove deletes only its own name. `origin: foreign` rows record a HASH only: `recorded_files()` (the library)
and the Disk page's own list skip them, so a file of another program never becomes "KAgent's". When the link cannot be made (`EXDEV`: a
subfolder that is another file system, or a file that cannot be read) the file is downloaded as before. A single file that was linked
has no row to show (rows leave the list when done), so the start answers `{"rows": [], "linked": [<dest>]}`, as a split set does.

The disk check counts the bytes of a file only when no file known to the lookup could be linked for it (a file found by the search is
counted as a download: the check is cautious, never wrong the other way). A read-only "Find duplicate model files" search on the Disk page
(part 10, below) groups files by size then SHA-256; nothing is deleted or linked from it.

### 7.1 Find duplicate model files (part 10)

Code: `kagent_core::health::cleanup::dupes` (the search), `dupes_state` (the one search of the daemon run), `kagentd/src/disk_dupes_api.rs`
(the route), `web/src/views/disk/Dupes.tsx` (the card under the cleanup groups).

- **Only the owner's click starts it.** No start at daemon start, no timer, no agent tool, no chat command. The route is under `/api/disk/`,
  so an agent token gets 403 and the agent's own door has no such route.
- **Read only by construction.** The folder is walked with the library's walk (`scan.rs`: regular files only, a link is never followed, the
  entry cap, and a 60 second time limit; a cut is a note) and every file is opened through `ModelsRoot::admit` for reading. No rename,
  removal, link or write exists in the code path; a test compares the folder name for name and byte for byte before and after. The result
  carries data only: no id, no action.
- **Where it looks.** The models folder (`ModelsRoot`) and nothing else: `.gguf`, `.bin` and `.onnx` files, KAgent's own folders under
  `<root>/kagent/` and every other entry of the folder, each path tagged KAgent's or another program's. Another runtime's store (Ollama's)
  is not searched. A folder that is not ready (missing, changed, unsafe, or swapped since it was opened) is `skipped` with the sentence of
  its state: not searched, not an error.
- **How a duplicate is decided.** Files are grouped by inode first (the same `(device, inode)` is ONE file with several names), then by
  size; only files whose size occurs for more than one inode are read, one at a time, in 1 MiB chunks, and equal SHA-256 means duplicate.
  A name is never a reason, and a file of another hash is not a duplicate. `wastedBytes` of a group is `size * (copies - 1)`; the total is
  their sum. One file with several names (hard links) outside a group is listed in `linked` and costs nothing; inside a group its names
  show under that one copy. An empty file is never a duplicate.
- **A file that changes or goes.** Size, time and inode are checked before and after the read; a file that vanished, was replaced or changed is
  left out with a note, never a crash. Hashes are not cached in `shards.json` (the search writes nothing; every file is read once).
- **Cost.** The search runs on a thread of its own (renice 19, ionice idle), one file at a time. Progress is bytes done of bytes to read,
  files done of files to read, and the current file. Cancel is a flag read between chunks: it takes effect within one chunk and the result
  keeps what was found, `cancelled: true`. One search at a time (409 `conflict` "a search is already running").
- **Routes.** `GET /api/disk/model-dupes` gives `{phase: idle|running|done|failed, totalBytes, doneBytes, filesTotal, filesDone, current, error,
  result}`; `result` is `{groups: [{sizeBytes, sha256, wastedBytes, copies: [{names: [{path, own}]}]}], linked: [{sizeBytes, names}],
  skipped: [{path, reason}], notes: [string], wastedBytes, files, cancelled}`. `POST` (no body) starts it, 202 `{started}`; `DELETE` cancels.
- **The page.** A card "Duplicate model files" under the cleanup groups with the button "Find duplicate model files", progress with Cancel,
  then the groups, "One file, several names" apart, the skipped roots with their reasons, and the sentence "KAgent removes nothing here".
  Paths, reasons and notes are plain text. There is no remove, trash or link button.

## 8. A change of the folder, and Move (parts 7 and 8)

**The change (part 7).** Only the owner's page changes `models.dir`: the `settings` tool refuses the key, an agent token gets 403 on every
`/api` route, no workflow, hook or Telegram command can. `POST /api/local-models/folder {path}` and `PUT /api/settings` run the same
`apply_quiet`:

1. `folder_http::asked_dir`: only a patch that names a `models.dir` unlike the one now is a change.
2. `folder_http::precheck` (before anything is saved): a training run or an OCR install that runs, a download that is not failed (this
   includes speech and OCR files), or a migration that runs: **409**. Then `LocalModels::check_folder_change`: the text and the value
   (`ModelsSection::validate`, section 1) and the LIVE checks: the folder exists, is a folder after resolving links and passes the trust
   rule (`ModelsRoot::first_sight`); **400** with "choose a folder that exists: <the sentence>" otherwise. A missing folder is never made;
   only the default `~/models` may be missing.
3. The save. Then `after_folder_change`: the first sight pins the new folder (`root.json`), the router STOPS (the models it loaded unload;
   the presets are written from the new folder at the next start) and starts again at once when `models.routerAtStart` is set, llama-server
   is installed and the folder is ready. Speech and OCR see the new folder at their next run. The models in the old folder are not used any
   more.

`POST /api/local-models/folder/repin {confirm: true}` is the owner's click on "Use the folder that is there now" for state `changed`: it
pins the folder as it is (same busy checks), stops the router and starts it again as above. `GET /api/local-models/folder` answers
`{path, state, message, freeMb}`.
A setting `models` that does not read makes the repin refuse with the settings error ("the setting models does not read"): it never pins
the default `~/models` (follow-up E).

**The previous folder.** `after_folder_change` keeps the pin the folder had before the change as `<data>/models/root.json.previous`
(0600, the same shape as `root.json`) before the new folder is pinned. It is only READ, through the same guard: `ModelsRoot::open` with
that pin (it must still be the pinned folder, pass the trust rule and not be a refused value). A previous folder that is now missing,
changed or unsafe is reported in the Move's plan with its sentence and is not walked.

### 8.1 Move (part 8, security work: it moves the owner's files)

Move brings KAgent's own model files that are not under `<root>/kagent/` of the folder in use into it, without a second copy left
behind and without ever losing the only copy. Nothing moves by itself: not at start, not at a change of the folder. Only the owner's click
on the page starts it (`POST /api/local-models/folder/move`, owner token only; no tool, agent token, workflow or hook reaches it; the
start takes a click value only `move_root/http.rs` can make).

**What is listed** (`move_root/plan.rs`), always from KAgent's own records, never by a name or a place alone:

| From | Named by | To (under the folder in use) |
|---|---|---|
| `<root>/<author>/<repo>/<file>` (the old layout of the folder in use) | a `shards.json` row (`download`, `link`), unchanged since it was recorded | `kagent/hf/<author>/<repo>/<file>` |
| `<root>/from-ollama/<slug>/<file>` | a `shards.json` row (any origin but `foreign`) | `kagent/from-ollama/<slug>/<file>` |
| `<root>/trained/<label>/...` | a `trained.json` in `<label>/` | `kagent/trained/<label>/...` |
| the same three in the previous folder | the same records | the same places |
| `<previous>/kagent/...` | the place (`Admitted.own`) | `kagent/...` (the same name below `kagent/`) |
| `<data>/speech/whisper/<file>`, `<data>/speech/piper/<voice>/<file>` | `installed.json` (name, size, SHA-256) | `kagent/speech/...` |
| `<data>/ocr/models/ocria-nano/<file>`, `<data>/ocr/tessdata/<file>` | the pins table (`ocr/pins.rs`: name, size, SHA-256) | `kagent/ocr/...` |

Listed as SKIPPED with the reason, never moved: a source that is a link, not a regular file, reached through a link, outside its base,
with a name that is not a plain name, or changed since its record (size and modification time where the record holds them; size and
SHA-256 for speech and OCR files, the hash read at the move); `.part`, `.moving` and `.migrating` files (unfinished); the trainer's cache
(`<previous>/kagent/hf-cache`, `<data>/training/cache/hf`: a download cache full of links, downloaded again when needed); anything
under the walk's caps (depth 6 below `kagent/`, 20,000 entries). A file of another program is never listed at all: it is not named by a
record of KAgent's. Names read from records and from disk are untrusted text: plain names only (no `..`, no absolute part from a
record), shown as plain text, never interpreted.

**The plan** is shown before any byte moves: every file with from, to, size and how (`rename` when the source is on the file system of
the folder in use, else `copy`), the skipped list, the bytes to copy and the room needed (the size of every `copy` file and 10 %, as
the migration; a rename needs none), the free space of the folder's disk, whether the llama.cpp router runs (it is stopped), and a
`planId` (the SHA-256 of the list). The start names the `planId` it was shown; a list that changed since is 409 "look again".

**Refused (409)** when the folder is not `ready`; while a download is going or waiting, a migration, a training run, an OCR install or
another Move runs (the Move takes the migration's lock `<data>/migrations/ollama.lock`, so neither runs beside the other, also from a second
daemon); when there is nothing to move; when the room is not there. While a Move runs, a change of the folder is 409 too.

**One file, on one file system** (no byte is copied):

```
journal: linking                          (written and synced before the action)
link(src, dst)                            fails if dst exists: nothing is ever replaced; EXDEV, EPERM, EOPNOTSUPP (no links there): a copy
check dst is src's (dev, ino) and size    else: failed, both kept, nothing removed
journal: placed
unlink(src); fsync(src's folder)
journal: sourceGone
records: src -> dst
journal: recorded
```

**One file, across two file systems:**

```
check the free space for this file (size + 10 %)            else the run stops: "not enough room", nothing of this file was made
journal: copying (temp = <dst>.moving)
create the temp (create-new), copy while hashing the source, keep src's modification time, fsync the temp and its folder
check src is still its (size, mtime)                         else: the temp is removed; failed, the source stays
journal: copied (hash, the temp's dev and ino)
read the temp back whole: its size and SHA-256 equal the source's, and the record's hash where it holds one   else: temp removed, failed
journal: verified
link(temp, dst) (fails if dst exists: never replaces), unlink(temp), fsync(dst's folder)
journal: placed
unlink(src); fsync(src's folder); journal: sourceGone; records: src -> dst; journal: recorded
```

**A destination that is already there**: the same inode as the source (a hard link made earlier) is the same file: the source name goes
(`duplicate`). Otherwise both files are read whole NOW (never a recorded hash): the same size and SHA-256 means the source is the
duplicate and it goes; another hash: skipped "another file is at <dst>: both are kept".

**The journal** `<data>/models/move/journal.json` (folder 0700, file 0600, written whole to a temporary name, synced and renamed at
every step, so it is always either the old or the new state). It holds the plan's files with, per file, its state (`planned`, `linking`,
`copying`, `copied`, `verified`, `placed`, `duplicate`, `sourceGone`, `recorded`, `skipped`, `failed`), the source's size and modification
time at the plan, the hash once read, and why. A journal line that cannot be written stops the run before the next action.

**Recovery** at the next start of the daemon (after the port is bound, right after the migration's), for a journal with no end, file by
file, so every file ends either "not moved" or "moved", never neither:

| State found | What is on disk | Recovery |
|---|---|---|
| `planned` | nothing was done | not moved |
| `linking` | `dst` may be a second name of `src` | `dst` that is `src`'s inode: it is placed (as below); else not moved |
| `copying`, `copied` | a temp, whole or in part | the temp is removed (only a regular file at `<dst>.moving` inside the folder): not moved |
| `verified` | the temp, or `dst` already linked from it | `dst` with the temp's (dev, ino) and size: placed (as below); else the temp is removed: not moved |
| `placed` | `dst` whole, `src` still there or gone | `dst` must be the recorded (dev, ino) and size, else failed and `src` is kept; `src` unchanged is removed; then the records |
| `duplicate` | `src` and `dst` | `src` still there: not moved (both kept, Move again); `src` gone: the records |
| `sourceGone` | `dst` only | the records |
| `recorded`, `skipped`, `failed` | final | nothing |

Recovery never hashes (it would hold the daemon's start); it removes a source only after the destination proves to be the file that was
verified before the stop (its inode and size). The journal then gets its end `interrupted`, and the page shows what happened to each file.

**Records** follow each file in the same step sequence (`recorded`): `shards.json` (the row's path, size and time), `measured.json`
(the key), `preset-ids.json` (the id that named the source names the destination: every setting that names the id stays; an id the
destination got meanwhile is dropped), `registered.json` (the key). Speech `installed.json` and the OCR pins name files, not paths, and
`trained.json` moves with its folder: nothing to change. The catalog's "installed" follows `dest_path`, and `presets.ini` is written from the
library at the next start of the router: a model that was installed stays installed, nothing is downloaded again. Not changed: the
journals of old Ollama migrations (their Undo then finds the target gone and leaves it).

**The router**: when the router KAgent started itself runs, the plan says so, and Start stops it (by its own process, never a process by
name, never the owner's own service). After the run it starts again when `models.routerAtStart` is set and the folder is ready.

**Cancel** stops after the file being moved, which ends consistently; the rest stays `planned` and a new Move lists them again.
**Not enough room** while running stops the same way. Folders are left as they are; nothing but the moved files and the temps is removed.

**After the Move** an old-layout file that was not moved (skipped) stays listed as "not in the folder's layout" and is not loaded
(section 4).

**Beside the Move** (fix round, S3, S5, S7, S9, S10):
- A new folder nested with the one in use is refused at the save (by real paths): inside its `kagent/` ("is inside the kagent folder
  of the models folder in use"), or holding it ("holds the models folder in use"). The plan also skips, with its reason, any file of a
  previous folder that is really inside the folder in use (the kagent folder, the old layout and the trained folders alike: follow-up D),
  and never moves a previous folder's mark (`marker::is_marker`).
- Remove (the library's and the catalog's) and Add from disk are refused with the same sentence while a Move or a migration runs
  (`models_busy()`): a file removed or added under the Move's feet would fail its steps (follow-up D).
- Nothing writes a model file while a Move or a migration runs: `models_busy()` refuses the Hub downloads (one file or a split set),
  the speech and OCR installs and a training run, and the transfer itself fails a row that reaches it then (the row says why; Resume
  after the Move). The other direction is the Move's own check (downloads, training, the OCR install); the Move sets its slot first and
  then looks at the downloads again, so a download that started after its first check stops it. Not tested: that interleaving itself.
- The Move's copy and the hashing of the duplicate lookup run on a thread of their own at idle CPU and IO priority (`renice`,
  `ionice`; `move_root/run.rs` `polite`): a lowered priority cannot be raised again, so never on a pool thread. Tests keep the normal
  priority.
- A copy's temp (`<to>.moving`) is removed after a failure only when it is the file this step made (its identity from the open): a
  name that was there already stays as it was.
- The transfer skips the guard only for a program's download into the data folder (the llama.cpp builds, the OCR helper's archive in
  `<data>/ocr/lit/`, by their groups and places). An old speech or OCR model row saved before the models folder, whose destination is
  in the data folder, meets the guard and fails with its sentence: Install it again and it goes into the models folder.

## 9. The page (part 9)

The **Models folder** card of Settings -> Models -> Local models (`settings/local-models/FolderCard.tsx`, `MoveCard.tsx`, `folder-api.ts`), above the
Library card. It replaces the old "Folder for models" row of the Library card: the folder changes only through
`POST /api/local-models/folder`, which runs the same checks as a save of `models.dir` (section 8). Everything the daemon says (a path, a
sentence, a file name, a reason) is shown as plain text, never as markup; long paths wrap anywhere.

**What is shown.** The folder in use (the daemon's `path`), "The default, in your home folder." or "The folder you chose.", a badge with the
state, the free space of its disk when ready, one sentence of the page saying what the state means and what the owner can do, and the
daemon's `message` under it when there is one. No model path outside the folder is ever offered anywhere on the page.

| State | Badge | What the page says |
|---|---|---|
| `ready` | Ready | KAgent loads, downloads and keeps models only in this folder. |
| `missing` | Not available | Nothing is at this path. If it is on another disk, mount the disk, then press Check again. Until then no model is loaded and nothing is downloaded. Button: Check again. |
| `changed` | Not the folder you chose | Something else is at this path now (another disk, or an empty folder where the disk should be). If the right disk is mounted, press Check again; if this really is the folder to use, press Use the folder that is there now (a confirm, then `POST .../folder/repin`). Buttons: Check again, Use the folder that is there now. |
| `unsafe` | Not usable | The folder does not pass the safety check; the daemon's sentence below says why (for permissions, which `chmod`). Fix it or choose another folder. Button: Check again. |

**Change folder.** A text field and "Save folder". The only check in the page is "a full path": it starts with `/` or `~/` (else Save stays
off and says so). Save opens a confirm: "KAgent will load, download and keep models only in <path>. The llama.cpp router stops and starts
again from the new folder. Models in the old folder are not used until you move them." After the confirm the page sends the path; a refusal
(400, 409) is shown as the daemon wrote it and nothing changes. The folder must exist: the page says KAgent never makes it.

**Move from the old folder** (the owner's steps; the daemon's rules are section 8.1):

1. "Look what would move" (off while the folder is not ready or a Move runs) reads the plan: the number of files and bytes, for every file
   its from, to, size and how (`rename`: no byte copied; `copy`: to another disk), the files that are NOT moved with the reason, the bytes
   to copy against the free space ("Not enough room ... Nothing moves" when `enoughRoom` is false), the folder before when there is one, a
   note when the router runs and will stop, and the sentence in `busy` when the daemon would refuse a start (then Start is off; "nothing to
   move" is one of them).
2. "Start" sends the `planId` shown. A 409 (the list changed, something is busy) shows the daemon's sentence with "Look again".
3. While the run is `running` the page reads `GET .../move/status` every 2 s (the timer is cleared when the run ends or the card goes away)
   and shows the file being moved, how many are moved, and every file with its step and, for a file that was not moved, its reason.
   "Cancel" (only while running) asks the run to stop after the file it is moving.
4. At the end: "N moved, M not moved", each not moved file with why. The library and the folder are read again.

**Not in the layout.** The Library card lists `notInLayout` (KAgent's own files outside `kagent/`) with: "These files of KAgent are not in the
folder's layout (`kagent/`), so they are not loaded until you move them." They disappear after the Move.

**Known gap.** The trust rule (section 6) does not detect a POSIX ACL that lets another user write; the page cannot show what the guard does
not know. Detecting it needs `getxattr`.

**Checked by** `scripts/test-models-folder-web.py` (a real daemon on a temporary KAGENT_HOME; the models folder is a throwaway folder in the
home folder, because a temporary folder is refused): the card and its state, a refused path, missing, changed and the owner's click, the
plan of a fake old-layout file, a plan gone stale (409), Start and the result, Cancel with nothing running (409), 900 px. A `busy` sentence
is produced by "nothing to move"; a busy sentence from a running download or training run is not produced by the suite.

## 10. Tests

Temporary folders only (never the owner's models folder, never `~/models`).

**The UI suites never run in the real home** (fix round, M5). Every suite daemon is started by `scripts/daemon_lib.py` `test_env`, which
sets `HOME=<KAGENT_HOME>/home` (made 0700): the daemon's default `~/models` and everything else it finds through HOME lie inside the
suite's temporary folder. A suite that needs a models folder uses `daemon_lib.models_folder(home)` = `<KAGENT_HOME>/models-folder`. A
temporary folder is refused as a models folder (section 1) except through the seam `KAGENT_TEST_TEMP_MODELS=1`, which `test_env` sets:
it is honoured only in a debug build (`seams.rs`) and only when the daemon's own data folder is inside a temporary folder
(`local_models/settings.rs` `temp_models_allowed`, a pure function tested with each input, and `temp_models_ok`, asked once per
process). The temporary roots are the fixed `/tmp` and `/var/tmp` (canonical), never `std::env::temp_dir()`, so `TMPDIR` cannot widen the seam.
`scripts/smoke-api.sh` starts its throwaway daemon with `HOME=<KAGENT_HOME>/home` too, and removes its `KAGENT_HOME` when it ends. Nothing is made in the owner's home and no suite sees the owner's `~/models`; `test-daemon-guard.py` checks the environment.

"Unmounted" is a missing folder; "another disk" is a folder with another inode at the path, or the folder replaced by a link. Part 2: the guard's tests in
`crates/kagent-core/src/models_folder/tests.rs` (links out, `..`, relative, a trailing link, a swapped root, unmounted, the trust rule,
the refused values, no fallback, the upgrade pin). Part 3: the call sites' tests and the walk test.

## 11. Speech, OCR and the trainer (part 5)

Their MODEL files are in the folder, their records and programs stay in `<data>` (the same line as section 4).

- **Local speech** (`speech/local/store.rs`): `installed.json`, `known.json` and the `run/` work folders stay in `<data>/speech/` (0700, the
  user's). The files are `<models>/kagent/speech/whisper/<file>` and `<models>/kagent/speech/piper/<voice>/<file>`. The `Store` holds a
  `ModelsLink` (`local_models/root.rs`: asks `LocalModels::models_root` each time, keeps no path): `choice_dir` and `dest` name a path only
  while the folder is `ready`; `make_choice_dir` is `own("speech/...")` (folders 0700, only below `kagent/`); Remove admits each file
  before it deletes it (by its real path) and removes the choice's folder only when it is empty. `ready()` hands the program the REAL
  path of the folder and of the main file, each admitted (`Want::Folder`, `Want::File`): a model that is not in the folder, or is a link out
  of it, is not run. A folder that is not ready means `installed` is false and `ready` answers the sentence of section 2: nothing is loaded.
- **The transfer** (`download_run::transfer`): every row writes through `destination` (the file and its `.part`), except the rows whose
  destination lies under the data folder (the llama.cpp builds and the OCR helper: programs, not models). So an unmounted disk fails a speech
  or language-data download and nothing is made on another disk.
- **OCR** (`ocr/locations.rs`, `ocr/install.rs`): the helper `lit` and its tarball stay in `<data>/ocr/lit`. The model package and the
  language data are `<models>/kagent/ocr/models` and `<models>/kagent/ocr/tessdata` (`Locations::path_of(Dir)` for "is it there",
  `Locations::models_root(Dir)` for what is handed to a program: admitted, real path). Install refuses with the sentence BEFORE anything is
  downloaded when the folder is not ready; the model pull runs with `LITEPARSE_MODEL_DIR` = `own("ocr/models")`; Remove asks the guard
  and refuses (deletes nothing) when the folder is not ready. `ocria_installed()` and `own_tessdata()` are false then. The test seam
  `KAGENT_FAKE_OCR` (and tests with `fake`) keep fixed folders; the seam refuses installs.
- **The trainer** (`training/`): `Host::models_root()` (the daemon's: `models_root_to_write`) replaces `models_dir()`. `HF_HOME` is
  `own("hf-cache")`; the pip cache stays `<data>/training/cache/pip`. A run is refused at Start (409, the sentence) and a trainer is not
  started when the folder is not ready. `register::place` writes the GGUF, the adapter and `trained.json` only through `destination`/`own`
  (`<models>/kagent/trained/<name>-v<N>/`); the scores written after the evaluation go through `destination` too.
- **Not moved** (from the plan, said so): a speech or OCR file an install made under `<data>` before this part is not found any more (the
  card says "not installed"); the Move of part 8 brings them. Nothing deletes them.

**A trained model arrives through a temp name and stays inside its run** (fix round, S6). The paths of the GGUF and the adapter come
from the trainer's JSON (a third-party program's output): they are used only when their real path lies inside the run's own folder,
reached through no link (`training/register.rs` `in_run`), and a link anywhere in the adapter folder stops its move. Across file
systems a file is copied to `<to>.part` (made new, 0600), synced, linked to its name (never replacing a file that is there) and the
temp removed, then the source; a crash leaves at most a `.part`, never half a GGUF under its own name.

## 12. Ollama's store (fix round, M3)

Ollama keeps its models in its own store (`$OLLAMA_MODELS`, else `~/.ollama/models`), outside the models folder and usually on the home
disk. KAgent therefore no longer puts anything there: `POST /api/local-models/pull` of a model Ollama does not have and Register
(`POST /api/local-models/library/ollama`, which makes Ollama copy the file) are refused with one sentence (`pull::OLLAMA_STORE`), the page
shows it in place of the buttons, and the training's fallback without `llama-server` is refused the same way. The models Ollama
ALREADY has stay usable exactly as before (listed, chatted with, Add to Models, Remove, Unregister). Nothing of Ollama's is removed,
migrated or deleted by this rule; removing Ollama is a later stage the owner has not approved. A two-way door: the constant
`pull::NEW_INTO_OLLAMA` turns both back on.


## 13. What the Move brings is not offered as Install (fix round, M4)

A model file of KAgent's that the Move would bring (section 8.1: the previous folder, the old layout of this folder, the data folder's
speech and OCR files, each named by KAgent's own record) is NOT offered as Install while it is there: a second download would be a
second copy of one model. The lookup is the Move's own plan (`move_root/waiting.rs`, read only), matched on the place an Install writes
to below `<root>/kagent/`:

- Views: a speech choice (`GET /api/voice/local`), the OCR model package and the language data (`GET /api/ocr`) and a llama entry of
  the list (`GET /api/local-models`) carry `inOldFolder`: the path of the old file, or null. The cards show, in place of Install or
  Download, "<name> is in the old folder: Move brings it (nothing is downloaded): <path>" with a link to the Move card. The path is
  shown as text.
- Routes: `POST /api/voice/local/{engine}/install`, `POST /api/ocr/install` and `POST /api/local-models/downloads` (one file or a split
  set, also a Hub file that is not on the list) answer 409 with the same words and the path while such a file is there, before
  anything is fetched or written. There is no "download anyway": the owner moves the file (or deletes it) first.
- Speech and OCR installs ask the folder they write to (the default `~/models` is made first, as those installs make it anyway); a
  Hub download and a view make nothing. While the default folder is not made yet (the owner went back to it after deleting it), a Hub
  download plans against its place read only (`Moves::move_plan_missing`): the previous folder's and the data folder's files are seen,
  the refusal is the same, and no folder is made for a download that is refused (follow-up B).
- The views do not walk the previous folder on every load (follow-up C): `waiting_for_move` keeps the last answer (`move_root/waiting.rs`,
  `Cached`) and reads the plan again only when the folder, `shards.json`, the previous pin or the speech record changed, when a Move
  ended or the folder was changed (`Moves::generation`), and at most 120 seconds (`TTL`) after the last walk; the age is looked at when
  a page asks, no timer runs (footprint.md). The install routes never use it: they plan fresh (`waiting_now`).
- A file no record of KAgent's names (another program's) is not the Move's and does not block an Install.

## 14. Not verified, and the known gaps (fix round)

Tested against fakes and temporary folders only. Not verified:
- [U] not confirmed: that this llama.cpp build's router, started with `--models-preset`, `LLAMA_CACHE`, `HF_HUB_CACHE` and `HF_HOME` at
  `<data>/models/router-no-cache` and `XDG_CACHE_HOME` at `<data>/models/router-xdg` (both inside KAgent's data folder, NOT inside the
  models folder), fetches and finds nothing outside them (M1 is enforced by the arguments and the environment KAgent gives it; the
  build itself was not run). Also [U]: whether llama-server writes a file there by itself; the first folder would then refuse every
  start after the first (it must stay empty), the second tolerates small files that are no model (follow-up A).
- A real unmount, a real second file system (the copy path is tested with the `exdev` seam), a real remount with new numbers (tested
  by a fake identity with the mark kept).
- ACLs: the trust rule reads the mode bits and the owner only; an ACL that lets another user write is not seen.
- The interleaving of a Move's start and a download's start in the same instant (section 8.1, "Beside the Move").
- Piper's and whisper.cpp's real file opens: KAgent admits every file of the choice; that the programs open nothing else by name is
  from their documentation.

Closed by the follow-ups (branch `v003/355-models-folder-followups`): the router's unknown cache lookups (A), a Hub download while the
default folder is not made (B), the pages walking the previous folder on every load (C), Remove and Add from disk during a Move and the
nesting skip in the trained and old-layout sources (D), the repin of an unreadable setting, `TMPDIR` in the test seam, the unused mark
check, `smoke-api.sh` in the real home and the stale-read check of the Local models suite (E).

Known gaps, each with its options in the fix round's report:
- The mark identifies the folder, not the disk: a copy of the folder with its mark (a restored backup) at the same path reads as the
  folder. The file system's UUID is not recorded (not built: the follow-up F was larger than its limit; plan: `Pin.fsUuid` from
  `/proc/self/mountinfo` and `/dev/disk/by-uuid`, refused on a different UUID, set at the next owner-confirmed repin).
- The repin card shows the old and the new identity as numbers; it does not show the mark or a disk name, and its request does not send
  the identity it showed back (not built, with the UUID).
- Duplicates are looked for in KAgent's own stores and the models folder; the stores other tools keep on the same disk (Ollama's
  blobs, the Hugging Face cache, LM Studio's folder) are not read (S8).
- The trust rule reads mode bits and the owner only; ACLs are not seen.
- Not run on the real build: llama.cpp (above), a real unmount and remount.
