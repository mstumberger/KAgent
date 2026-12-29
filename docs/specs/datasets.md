# Training datasets from the Hugging Face Hub (A-d5, v0.0.3)

Status: spec written before the code (the first commit of the feature). Plan: `plans/plan-training-dataset.md` (local, not committed); the
facts it stands on: `plans/facts-hf-datasets.md` (F1 to F67, U1 to U12, from the Hub's own documentation pages; nothing was run against the Hub).
Related: `training.md` section 18.4 (the registry of datasets on disk), `local-models.md` (the downloader, the models folder), `api.md`
section 19b (the routes).

## 1. What it is, and the rules that do not bend

The owner types a dataset id on the Training page, KAgent shows what is there without downloading any data file, and the owner's click
downloads the files they chose. The files are turned into KAgent's example format and registered in the dataset registry of
`training.md` section 18.4 with `origin: "hub"`. From there every existing rule holds unchanged (licence rule, check at Start and at import,
bounds, secrets, held-out, duplicates).

1. **Only the owner's click starts a download.** The route is on the owner-token router with a click token type (`DatasetClick`, made in one
   place). No tool, agent token, MCP route, setting or model reaches it. A test walks the sources and fails when another caller appears.
2. **The download and the preview execute, import, unpickle or unpack nothing of a dataset** (F56 to F59). A `.py`, a notebook, a pickle, an
   archive is never offered, whatever the viewer says. The rows are not inert: the validator compiles and runs their Rust `solution` and
   `tests` like every sample (`training.md` section 18, "validated like every other sample"), and it does so only inside the strict sandbox
   (bwrap; section 8). A Parquet file is parsed by pyarrow inside the same strict sandbox (section 8).
3. **Rows, cards, file names and error bodies are untrusted data** (section 7.4): shown as text, bounded, control characters escaped. They
   reach no model prompt.
4. **The same downloader as models.** Resume, the free-space check, pause, cancel and "verify before rename" are the downloader's; this
   feature adds a caller and one more check (the git blob id of a small file), never a second downloader.
5. **No new secret.** The existing token slot `HF_TOKEN` (Settings -> Models -> Download models) goes to `huggingface.co` only. The viewer client has no
   token at all.
6. **Remove deletes only what KAgent wrote** and follows no link.
7. **KAgent does not check a licence.** It shows what the card says, asks the owner to read it, and hands the text to the registry's own rule.

Out of scope in v0.0.3: CSV/TSV, text, Arrow, WebDataset `.tar`, `.zip`, compressed `.jsonl.gz`/`.zst` of the repository itself (the converted
Parquet covers public CSV and compressed datasets, F42 to F45); image, audio and video columns; the viewer's `/rows`, `/search`, `/filter`,
`/statistics`, `/croissant`; sending the token to the viewer; requesting gated access (F31: the browser only); a search of the Hub's dataset
list; any tool that tells a model which datasets exist (no tool changes at all); a "system" column (the example format has none); training on
non-Rust data (the validator checks Rust; a dataset without usable rows is refused by the registry's rule 6, and the card says so before the click).

## 2. The flow

1. The owner types `author/name` or the dataset's Hub URL on the Training page and presses **Look at it**.
2. KAgent reads, without a data file: the Hub's info (commit, card fields, gated flag), the file tree at that commit, the README text (capped),
   and the viewer's validity, splits, sizes, features, converted Parquet list and first rows.
3. The card shows the licence as the card states it (or "The card names no licence."), splits with rows and bytes, the files with sizes
   (offered, and not offered with the reason), a few first rows as plain text, and a column mapping.
4. The owner picks a source (the repository's own files at the pinned commit, or the viewer's converted Parquet), the files and the columns,
   ticks "I have read the licence and may use this data", and presses **Download**. The size and the free disk are shown before the click.
5. KAgent downloads through the downloader (`local_models` rows), verifies each file (section 5), turns the rows into JSON Lines
   (`instruction`, `solution`, `tests`, `explanation`) and registers the result.
6. Formats read: Parquet (through a sandboxed helper, section 8), JSON Lines and JSON.

## 3. Calls and bounds

All calls are GET. Hub calls go through the Hub client of `local_models` (the owner's `HF_TOKEN`, to `huggingface.co` only). Viewer calls
go through a second client, `Hub::viewer()`, built with no token and the same host rule (`datasets-server.huggingface.co` is a subdomain of
`huggingface.co`, F6/F7, so `HUB_DOMAINS` already covers it). Redirects are followed by hand, at most 5 hops, every hop admitted again
(https only, a host of `HUB_DOMAINS`); a redirect off those hosts is refused (F6 to F8).

**Preview** (on the owner's press; a network call is never made earlier):

1. `GET /api/datasets/<repo>` (U5; no `blobs=true`), cap 1 MB, 20 s. Read `sha` (40 or 64 lower-case hex, else refuse: "the Hub did not name
   the commit of <repo>: nothing is shown or downloaded"), `cardData`, `gated`, `private`.
2. `GET /api/datasets/<repo>/tree/<sha>?recursive=true` (F14, U2, U4): each page 1 MB, at most 10 pages (`Link` `rel="next"`; no `Link` is
   one page) and 10 000 entries; past that `listing_cut` and "the listing has more than 10 000 entries: the first 10 000 are shown".
   A next link is followed only at the same tree address of the Hub (a link starting with one `/` is read against the Hub's address first);
   a next link that is not followed (another place, the revision written another way, a relative form) also sets `listing_cut`, so a
   missing page is never shown as a complete list.
3. `GET /datasets/<repo>/resolve/<sha>/README.md` (F1, F22), cap 64 KB, cut and not refused; 404 means no card text.
4. The viewer (base `https://datasets-server.huggingface.co`, F46), each answer cap 2 MB (`VIEWER_CAP`), 20 s, at most 7 calls per preview
   (U10): `/is-valid`, `/splits`, `/size`, `/info?config=<first config>`, `/parquet`, `/first-rows` for the first split of the first config
   (`train` when present). A 401, 404, 500 or 501 sets the viewer state to "none" with the reason in words; a 503 sets "pending" with the
   `Retry-After`; nothing is retried by itself. **A viewer failure never fails the preview.**
5. Only when `/parquet` listed files: `GET /api/datasets/<repo>/tree/refs%2Fconvert%2Fparquet?recursive=true` (F2, F14, U2) for their
   `lfs.sha256` and sizes. A converted file without a hash there is not offered ("no published checksum"); a size that differs from the
   `/parquet` size is not offered ("the two listings of the Hub disagree on its size").

A second rows call (`/api/training/hub/preview/rows`) makes one `/first-rows` call for another split.

**Download start** (on the owner's press): the tree of the chosen source is fetched again at the same revision, and every chosen file must have
the same path, size and hash as in the preview, else 409 "the dataset changed on the Hub since you looked at it (<path>): look at it again".
Then one resolver call per file: `https://huggingface.co/datasets/<repo>/resolve/<rev>/<path>`, `<rev>` the commit sha or
`refs%2Fconvert%2Fparquet`, each path part percent-encoded. Calls per preview: 3 Hub API (plus tree pages), 1 resolver, up to 7 viewer; per
download 1 to 2 Hub API and N resolver (F38).

**The rate limit** (F36 to F38). A 429 of the Hub or of the viewer is `HubError::Limited { bucket, wait_s }`, parsed from the header
`RateLimit: "<bucket>";r=<n>;t=<s>` by `local_models/hub/limit.rs` (spaces and the order of the parameters do not matter; with several buckets
the one used up, `r=0`, wins; a bucket name is kept only when it is a short plain word, since it goes into a sentence). A header of another
shape gives no bucket and no wait. GitHub's clients keep their own refusal (`RateLimited`). Every call that reads a Hub answer (`get_json`,
`get_json_capped`, `get_text_at`, `open_url`, `open_file`) reports it; the downloader's refusal maps it to the upstream case with the same text. The
header's shape is from documentation, not recorded (the owner's checklist, section 13). `get_json_capped(url, cap)` is `get_json` for a whole
address and a body cap (the viewer's 2 MB); `HubError::TooLarge` names its cap.

Facts not recorded (the owner's checklist, section 13): U2 (the revision forms `resolve` takes), U3 (`Range` after the redirect: a 200 to a
ranged request already means "start over" and the whole file is hashed), U4 (the tree's paging by `Link`), U5 (the info URL and fields), U7
(the raw field names: the parser accepts `lfs.sha256`, and also `lfs.oid` as `sha256:<64 hex>` or `<64 hex>`; the blob id from `oid`, `blobId`
or `blob_id`; `type` `file` or `directory`; anything else is not offered "the Hub's listing gives no checksum for it").

## 4. What may be downloaded

A tree entry is offered only when ALL hold; else it goes to "not offered" (at most 200 shown, the count kept) with the first reason that applies:

1. Its path has at most 8 parts and 400 characters, each part passes the library's `safe_part` (not empty, not `.` or `..`, no leading dot,
   ASCII letters, digits and `-_.+() =,[]` only). Reason: "not a name KAgent writes to disk". (Escapes, absolute paths, backslashes, control
   characters, NUL and look-alike Unicode all fail here.)
2. Extension (lower case, last suffix only): `.parquet` is Parquet, `.jsonl` JSON Lines, `.json` JSON. Everything else is not offered:
   - `.py`, `.sh`, `.so`, `.ipynb`, `.exe`, `.bat`: "a program: KAgent never runs anything from a dataset"
   - `.pkl`, `.pickle`, `.pt`, `.pth`, `.bin`, `.ckpt`, `.npy`, `.npz`, `.joblib`: "may hold a pickle: KAgent never unpickles" (F56)
   - `.zip`, `.tar`, `.gz`, `.tgz`, `.zst`, `.bz2`, `.xz`, `.lz4`, `.7z`: "an archive or compressed file: not unpacked in this version"
   - `.csv`, `.tsv`, `.txt`, `.arrow`, `.lance`, `.md` and any other: "not a format KAgent reads (Parquet, JSON Lines, JSON); the converted Parquet may hold it"

   (The README and a licence file are fetched separately, section 6, and never offered as data.)
3. A `.json` file above 16 MB: "a .json file is read whole: above 16 MB it is not offered".
4. Above 5 GB: "above 5 GB: KAgent takes files up to 5 GB".
5. No checksum: `sha256` (64 hex) when `lfs` is present, else `blob` (40 or 64 hex). Neither: "the Hub's listing gives no checksum for it".
   `lfs.size` and `size` must agree when both are given, else "the Hub's listing disagrees on its size".

The download body is checked again on the server (the filter is also refused at the route, not only hidden): every path must be an offered
file of the chosen source of that preview (400 "<path> is not offered: <reason>" or "<path> is not in the listing"); 1 to 64 files, no path
twice; at most 20 GB in all (400 "the files chosen are <n> GB: KAgent takes at most 20 GB for one dataset"). The card warns above 2 GB: "A run
takes at most 20 000 rows of a dataset; the first file usually holds more than that." It preselects only the first file of the first split.

## 5. Verification and the snapshot

- LFS and Xet files (F11, F65): the downloader's own check, the size from the listing and the SHA-256 of the whole file before the rename.
- Small files (`lfs` absent): the row has `blob` and no `sha256`. At the Verifying step the downloader computes the git blob id,
  `hash("blob <len>\0" ++ bytes)` with SHA-1 for a 40-hex id and SHA-256 for a 64-hex id (U12), and compares. A mismatch deletes the part file
  and fails the row: "the file did not match the Hub's git id and was deleted". A dataset file with neither hash is refused at start.
- Every file: the bytes may not exceed the listed size.
- `source: repo` downloads at the commit resolved at the preview, in every URL. `source: parquet` cannot be pinned to a commit by documented
  calls, so the listing's hashes are the pin: a moved branch makes the hash differ and the row fail with "the file changed on the Hub since you
  looked at it: look at it again".

## 6. The licence

- Shown before the click from `cardData`: `license` (a string or a list), `license_name`, `license_link` (F60, F61) as text; missing: "The card
  names no licence." Always followed by "KAgent does not check a licence: read it on the dataset's page before you use the data." and the dataset
  URL as text. The Hub does not verify the declared licence (F62).
- **Download** is disabled until the owner ticks "I have read the licence and may use this data"; the server refuses a body without
  `licenceRead: true` (400 "tick that you have read the licence").
- KAgent decides nothing itself: the README of the commit and a root file named exactly `LICENSE`, `LICENCE` or `COPYING` (bare, `.md` or
  `.txt`, any case; at most 1 MB; verified by its listing hash) are downloaded with the data and copied into `rows/`, so the registry's rule
  (`training.md` section 18.4: the owner, a file, the card) gives `licence` and `licenceFrom` as for any dataset on disk. The optional `licence`
  of the body is the owner's statement of that rule (rule 1). An unknown licence stays refused at Start unless `allowUnknownLicence`.

## 7. Rows, the mapping and what the page shows

1. **The mapping guess**: the first viewer feature named `instruction`, `prompt`, `question` or `problem`, and the first of `solution`,
   `output`, `response`, `completion`, `answer`, `code` (the registry's field names); `tests` or `test`, and `explanation` or `rationale`, when
   present. Without a viewer answer the guess is `instruction` and `solution` and the owner may type names.
2. **Preparation** writes one `rows/<path with / replaced by __>.jsonl` per data file, each line `{"instruction", "solution", "tests"?,
   "explanation"?}`. A mapped cell must be a string; anything else drops the row (`schema`). Every written string goes through `clean_text`:
   NUL and other C0 controls except `\n` and `\t`, DEL, C1 controls, and the bidi controls U+202A to U+202E and U+2066 to U+2069 are removed.
   A cell above 256 KB drops the row (counted in `dropped`); at most 200 000 rows in all (the row budget) and 1 GB written (the byte budget),
   then it stops, keeps the rows written and the item's note says "prepared the first <n> rows (cut at the row budget)" or "(cut at the byte
   budget)", `<n>` being the daemon's own count. Two chosen files that would make the same rows file (`a/b.jsonl` and `a__b.jsonl`, or `x.json`
   and `x.jsonl`) are refused at the download (400 "<a> and <b> would be prepared into the same rows file: choose one of them"), never one
   written over the other. A JSON Lines or JSON file is opened through the models folder's guard (inside the folder, no link on the way), as the
   Parquet input is. **Prepare** takes its lock first: the item becomes `preparing` under the state file's lock before any work (the last file's
   done hook does the same), so a second click, a Cancel or a Remove meets `preparing` and is refused. JSON Lines and JSON are read in the daemon with the registry's bounded reader (a line above 256 KB is not read).
3. The registry then inspects the rows folder (every check of 18.4) and records the dataset, `origin: "hub"` with `hub: {repo, revision, source,
   key}`. No usable row: the item fails with the registry's own sentence.
4. **Untrusted data.** Card text, README, feature names, file names, cell values, and viewer and Hub error bodies are data. The page renders
   them as text (never as HTML, never as a link target except the dataset URL KAgent builds from the validated id). Rows reach no prompt: they
   go from `rows/` through the registry's import into `samples.jsonl` and `train.jsonl` and are validated like any sample. If a later feature
   puts a dataset row into a model prompt, it wraps it as `training.md` section 18.3 wraps the owner's code (the DATA sentence, a 16-hex random
   marker, the refusal of folded words). Error bodies are never shown raw: the client maps statuses to KAgent's own sentences; the viewer's
   `error` string may be shown cut at 300 characters through `clean_text` as "the viewer says: ...".
5. **The preview's cells**: at most 5 rows, 20 columns, 2000 characters a cell (cut at a character boundary, marked cut); a non-string value
   is compact JSON; control and bidi characters are shown as `\u{XXXX}`, never removed silently in the preview. A `/first-rows` answer above
   the 2 MB cap gives no rows and the reason is said.

## 8. The Parquet reader

A script shipped with KAgent (`training/data/parquet_rows.py`, embedded in the binary, written to the job's scratch folder, never taken from a
dataset) is run by the training environment's Python with `-I` inside the validator's sandbox (`kagent_core::sandbox`: no network, 2048 MB,
16 tasks, 30 minutes a file, a fresh work folder holding only the one input file and the script, the environment folder as the read-only
toolchain, and an environment of its own: `PATH`, `HOME`, `LANG`, `TMPDIR` and two Python switches, nothing of the daemon's). The input is
admitted by the models folder's guard first, then bound read-only into the sandbox at `/input/data.parquet` (`sandbox::strict_line`: a
`--ro-bind` after the work folder's bind), so the job cannot change the verified file and nothing is linked into the writable work folder or
copied to another disk; the work folder holds only the script and the output. It reads only the mapped columns
in batches of 256, refuses a column that is missing or not `string` or `large_string` (exit 3, one line naming the column) and writes one
compact JSON object per row, `{"i", "s", "t"?, "e"?}`, to `out.jsonl` in the work folder (the sandbox keeps only the last 200 KB of standard
output, too little for the rows). The daemon opens that file only when it is a plain file with one link that is not a link itself, reads it
bounded (a line above 256 KB dropped, at most 200 000 lines, 1 GB), keeps only the four keys, applies
`clean_text` and the mapping, and writes the `.jsonl` itself. The work folder is removed when the job ends. The script imports nothing but
`sys`, `json` and `pyarrow.parquet` (the last only in `main`, so its counting function `rows_out` is tested with plain Python). The sandbox is
never loosened to make it run.

**Budgets** (security work): the daemon passes what is left as three numbers at the end of argv (never through a shell): rows (200 000 minus the
rows written so far), bytes (1 GB minus the bytes written so far) and the cell budget (256 KB). The script drops a row whose mapped cell is above
the cell budget before it builds the row (the daemon's rule for JSON Lines, the same count in `dropped`), and at the row or the byte budget it
stops cleanly: exit 4 and a last line `budget rows` or `budget bytes`. So it stops before the sandbox's file size limit (1 GB) can kill it. The
daemon reads the rows written so far and sets the note of section 7.2 ("prepared the first <n> rows (cut at the row budget)"); it keeps its own
caps whatever the script wrote or said, and the count in the note is its own. The script's line only selects one of KAgent's two sentences.

**Hub data runs only inside the strict sandbox** (security work). Under the unshare fallback of `kagent_core::sandbox` the owner's uid can
still write outside the home folder and reach `/run/user/<uid>`, so a hostile file is not contained there. Every program that reads Hub data
asks `sandbox::strict` first (bwrap proven by the probe, or the sentence "data from the Hugging Face Hub runs only inside bubblewrap: install
`bubblewrap` (`bwrap`) and make it work here; the weaker unshare sandbox does not contain a hostile file, so it is not used for this"), before
any Hub file is handed to it, and `sandbox::run_strict` asks again when it starts the program. The two callers: the Parquet reader (the item
becomes `NeedsPrepare` with that sentence) and the validator of a run whose samples hold Hub data (the run pauses, kind `sandbox`, with that
sentence, before any sample is compiled). **Hub data** is a dataset that the registry recorded from the Hub (`origin: "hub"`, `hub: {...}`), that
the run's own record at Start marks `hub: true`, or that lies inside a Hub item's folder (an ancestor holds `kagent-dataset.json`): a dataset the
owner edits and adds again by hand is still Hub data. Other callers of the sandbox keep its fallback (a later, separate item).

When the environment is not ready, has no `pyarrow`, or the strict sandbox is not there, the item becomes `NeedsPrepare` with the reason ("set up the
training environment first: it reads Parquet", "the training environment has no pyarrow", or the sandbox's own text) and a **Prepare** button;
JSON Lines items never need it. Fallback if the owner wants Parquet without the training environment: the `parquet` crate in a sandboxed
`kagentd dataset-rows` helper (decision D2 of the plan).

## 9. Disk

- Layout: under the models folder, as the models folder setting resolves it (`local-models.md` section 9; this feature does not restate or
  change it), in KAgent's own part of it (`models-folder.md` section 4: KAgent writes only under `<root>/kagent/`):
  `kagent/datasets/<author>/<name>/<rev12>-<source>/` with `raw/` (the downloaded files, repository paths kept) and `rows/` (the prepared
  `.jsonl` files and copies of `README.md` and a licence file). `<rev12>` is the first 12 hex of the commit for `repo`, and of the SHA-256 of the
  chosen listing for `parquet`. Not under `<data>/training/`: KAgent's data folder is a protected place and the registry refuses a dataset
  there (18.4 check 2, again at Start and at import); a carve-out would weaken that rule. A models folder that is, or holds, a protected place is
  refused: "the models folder <path> is a protected place: datasets are not put there".
- State: `<data>/training/hub-datasets.json` (`{schemaVersion: 1, items}`, temporary name and rename), and in each item folder
  `kagent-dataset.json`, the manifest of every relative path KAgent wrote there, the only list Remove deletes from. Previews live in memory:
  the last 30 minutes, at most 8.
- Rows of the downloader (`training-dataset` group) also show in Settings -> Models -> Download models. After a restart they come back
  `paused` (the existing rule); the card shows "paused" and Resume.
- **After a stop of the daemon** (security work), when the datasets part starts and before the done hook is set: an item left `preparing`
  becomes `needsPrepare` ("the preparation was cut off when KAgent stopped: press Prepare") and its partial rows files
  (`rows/<name>.jsonl.part` of its data files) are removed, only when the item's folder is still the one made at start and every folder on
  the way is real (a link is removed as a link, never followed). An item left `downloading` with every file done becomes `needsPrepare`
  ("every file was downloaded when KAgent stopped: press Prepare to make the rows"); one with a file whose download row is gone becomes
  `failed` ("the download of a file was lost when KAgent stopped: remove the dataset and download it again"); one whose rows came back
  `paused` stays `downloading` and Resume continues it. The Parquet reader's leftover work folders (real folders `ds-*` of
  `<data>/training/work`, never a link) are removed. Nothing else outside the item folders is touched.
- Free space: the preview shows the models folder disk's free bytes; at start the need is the chosen bytes + 10 % + 1 GB for the rows (409 "not
  enough disk space: <free> MB are free in <dir> and <need> MB are needed").
- Caps: 64 files, 5 GB a file, 20 GB a dataset, 200 000 rows, 1 GB of rows.
- Start refuses an existing item (the same repository, revision, source and files) or item folder (409 "this dataset is already downloaded:
  remove it first") and a Move or a migration of the models folder that is going (409, the models folder's own sentence; the transfer asks
  again). It makes each folder on the way through the models folder's guard (`ModelsRoot::own`: one level at a time from the pinned root, a
  link or a file on the way refused; 409 "<the guard's sentence>: nothing is written there"), writes the manifest first (a new file, never
  over a name that is there), then the item, then one row per file.
- **Remove** (security work): refused while preparing; cancels the rows; removes the registry entry; then, for each manifest path that is
  lexically under the item folder, with every component from the item folder down a real folder, removes the leaf with `remove_file` (a link
  is removed as a link, never followed); then manifest folders deepest first with `remove_dir`; what could not go is returned as
  `leftInPlace`. The item folder's canonical path must equal the one recorded at start, else nothing is deleted (409 "the folder of this dataset
  moved or became a link: nothing was deleted"). **After a change of folder plus a Move** the recorded folder is gone: Remove looks at the same
  place under the models folder as it is now (`<root>/kagent/datasets/...`). A real folder there with its canonical path and its manifest is
  the item's, and Remove deletes there as above; anything else there is refused with the path (409 "the files of this dataset are in <path>,
  which is not a folder KAgent made (it moved or became a link): nothing was deleted"); nothing at either place means the files are gone and
  only the item goes. Without the models folder (a disk that is not there) nothing is deleted and the item stays (409, the folder's sentence
  and ": nothing was deleted"). This replaces the earlier statement that Remove refuses after a Move: it dropped the item and left the files.
- **During a Move or a migration** of the models folder (`models_busy`), Remove, Prepare and Cancel are refused with the folder's own sentence
  (409), and the start asks again right before its first write. Cancel is refused too: no download runs then (a Move starts only when no row
  is going or waiting, and the transfer refuses during it), so the refusal leaves nothing running.

## 10. Errors and words

- Bad id: 400 `"<x>" is not a dataset id (author/name)`; the Hub URL forms `https://huggingface.co/datasets/<a>/<b>` are accepted.
- 404 on the info call: "the Hub has no dataset <repo>, or it is private (the Hub answers the same for both)" (U8).
- 401 or 403 without a token: 409 "<repo> is gated or private: accept its terms on https://huggingface.co/datasets/<repo> in your browser, then
  paste a Hugging Face token in Settings -> Models -> Download models". With a token: 409 "the Hub refused the token for <repo>: accept the dataset's terms on
  the site with that account" (U8, U9). A gated card (`gated` not "no") says this before anything else; the viewer never gets the token, so a
  gated dataset has no viewer preview (F34).
- 429 of the Hub or the viewer: the page gets 429 with `{error, waitS, bucket}` and the text "the Hub's rate limit for <bucket> requests is used up:
  try again in <s> s", or without a wait "try again in a few minutes". A file that gets 429 fails its row with the same text; Resume later.
- 502: "the Hub could not be reached: <why>" (no URL query, no token).

## 11. Routes and who may call them

Owner-token API (`api.md` section 19b): `POST /api/training/hub/preview`, `POST /api/training/hub/preview/rows`, `GET` and `POST
/api/training/hub/datasets`, `POST .../datasets/{key}/cancel`, `POST .../datasets/{key}/prepare`, `DELETE .../datasets/{key}`. Bodies are parsed
into types with `deny_unknown_fields`. The handlers of the download and of prepare are the only makers of `DatasetClick`. Pause and Resume of one
file use the downloader's own routes. The route walk lists the seven paths as owner-only (an agent token, a run token and no token are refused),
and a source walk fails when `DatasetClick(` is made anywhere else or a file under `tools/`, `agent_api/`, the MCP server or the settings tool
names `training::hub`. The preview is a POST: a network call only on the owner's press, no prefetch.

## 12. The card (the Training page)

A card "Datasets from Hugging Face" after the Runs card. Before any press only the field ("Dataset on Hugging Face", placeholder `author/name`)
and **Look at it**; while waiting "Asking the Hub...". The preview: the gated sentence first when gated; the card facts; "Licence: <text>" or
"The card names no licence."; the sentence of section 6; the dataset URL as text and a link only to the URL built from the validated id; the README
in a collapsed block as text ("(cut at 64 KB)"); the splits table ("at least" when partial); the viewer's state when not ok; the source choice;
the files with checkboxes and sizes, the total and the free space, the 2 GB warning; "Not offered (<n>)" with the reasons; the first rows as
text with a split picker; the mapping (selects from the features, two required and two optional, or text fields without features); "KAgent
trains Rust tasks: rows need an instruction and a Rust solution; others are dropped."; the licence tick; **Download** (disabled until the tick
and one file; the body is exactly `{previewId, source, files, mapping, licenceRead}`). Items: repo, revision, source, state, per-file bars, the
error, rows and dropped, the licence badge, Cancel, Resume, Prepare, Remove (a confirmation naming the folder; "left in place" lines after). The
page polls every 2 s only while an item downloads or prepares. Every string from the API is text.

## 13. Tests, and what is not verified

Tests use two fakes on port 0 (a Hub and a viewer, `local_models::hub::fake::FakeHub`), temporary folders and no network. Fixtures written from
documentation carry "from documentation, not recorded". By part: the rate limit and the viewer client (the header parse, a 429 with and without
header, GitHub's refusal unchanged, the viewer client never sends a token, a capped answer above its cap); the listing and the formats (every
extension with its reason, path escapes, sizes, hashes, paging); the preview (gated, missing, rate limited, hostile text, bounds); the
downloader (blob id, wrong hash, more bytes than listed, redirect off the Hub or to http, the token only to the Hub); the download (licence tick,
changed listing, disk, protected folder, a link on the way, Remove following no link); preparation (mapping, cleaning, caps, the helper's
bounded output, the job has no network); the routes (the table, unknown fields, the callers walk); the web suite.

Not verified by the build (fakes only): every real Hub and viewer answer shape, including the `RateLimit` header; a real gated or private dataset
with a token; a real CDN or Xet redirect and `Range`; a real Parquet file through pyarrow in the sandbox (pyarrow in the training environment is
not in the facts file); a real licence card; training on a downloaded dataset. The owner's checklist is the `curl` list of the plan's section 7
(U2 to U5, U7 to U10, U12, F37); its output updates the fixtures to "recorded <date>".

## 14. Facts relied on

F1 (resolve URL), F2 (`refs%2Fconvert%2Fparquet`), F3 and F6 to F8 (redirects, hosts), F4 (`Range`), F9, F11, F16 (hashes, tree entries), F13 to F15
(tree, paging), F18 (info fields), F19 (missing equals private), F22 to F29 (card), F30 to F33 (gated), F34 and F35 (viewer statuses), F36 to F38
(rate limits), F39 to F45 (formats, converted Parquet), F46 to F54 (viewer), F56 to F59 (never unpickle, no script), F60 to F62 (licence), F64
and F65 (Xet over plain HTTP). Unverified, handled as in the sections above: U1 (not used), U2 to U5, U7 to U10 and U12 (checklist), U6 (not used),
U11 (a script is never offered, a 501 shows the file list only).
