# Spec: free the GPU, memory and swap (v0.0.3)

This is a working computer. What KAgent and its llama.cpp servers hold is given back when it is idle, and at once when the owner asks.

## 1. A model that cannot take the request is not loaded

Observed 2026-12-29: a model with a window of 4,096 was picked. The smallest request (prompt, 8 tools, the last message) was 6,108 tokens. The
request was sent, the router unloaded the 35B model, loaded the 3B one, answered 400, and loaded the 35B one again: 44 s of "Waiting" and no reason shown.

- Before a request leaves, when the window is KNOWN (the server's word, `local-models.md` 13E.2, or the owner's own `contextWindow`), the
  smallest possible request is estimated: system prompt, declared tools, and the last user message with what came after it (notes, tool steps),
  at 4 characters a token, so the estimate errs low. When it is larger than the window, nothing is sent and no model is loaded or unloaded.
  A window that comes only from a default rule never blocks a request. The check comes before compaction: no summary is made for a model
  that cannot take the request.
- A llama.cpp router says a model's `n_ctx` only once it is loaded, so for a model whose window is not known yet `GET <root>/models` is read
  first (a loopback provider, the checks of `local-models.md` 13E.2): the number after `--ctx-size` in that model's `status.args`. It loads and
  wakes nothing. No args, or a `--parallel` other than 1, is unknown and never blocks. The server's own `n_ctx` wins over it and the owner's
  `contextWindow` over both. KAgent's own router needs no read: its presets' windows are on the model rows.
- When the window is still unknown the request is sent; a 400 for a full window shows the notice below and the walk goes on.
- A summary (compaction) made before a request can take long (it did: 39 s on 2026-12-29, by the fast model, another provider). The waiting
  line says "summarizing the earlier conversation with <model> first".
- Tools are reduced first (the existing small-window rule), down to none, before the request is given up.
- The turn goes on with the next model of the walk. The owner sees a notice: "<model> has a context of 4,096 tokens and this conversation
  needs at least 6,100. Answering with <next>. Raise its context, or start a new conversation." Without a next model the turn ends with that text.
- After a 400 of a full window that compaction could not solve, the same notice is shown (the numbers from the server's answer).
- This is not a failure of the provider: the model is not left out for 60 s or longer, and no failing-provider toast opens.

- **A look-up loads nothing.** `GET /props?model=<id>` makes a router load that model and unload another (observed 2026-12-29, b13435); with
  `&autoload=false` it answers 400 instead. KAgent always sends it.
- **The owner's router under another template** (`custom`) is known by its model list (rows with `--ctx-size`): it gets the "loading <model>" line and
  the one retry of `local-models.md` 13.6. `/props?model=` is read only after a request to it, never before.
- **Two requests that cross**: a router can unload a model between its load and the request (400 "model name=X is not running"). That is asked once more.
- **The title** of a conversation is made by the fast model, else by the conversation's own model, else by the chat model. Left: with no fast model and a
  chat model whose window is too small for the turn, the title request (it fits) still loads that model.

## 2. What is held (`GET /api/resources`)

`{gpus: [{index, name, usedMb, totalMb}], memory: {availableMb, swapUsedMb, swapTotalMb}, held: [{id, kind, name, state, busy, gpuMb, ramMb, swapMb, freeable, why}], others: {gpuMb, swapMb}}`

`held` has: models of KAgent's own router; models of the owner's own llama.cpp router when it is an enabled provider at a loopback address
(13.8, 13.1a); local Ollama models that KAgent asked for (the keeper's list); programs KAgent runs that hold graphics memory (kind `helper`,
`freeable: false`); the daemon itself (`freeable: false`). Any other program is only a sum in `others`: never named as KAgent's and never touched.
- A router of the owner's is recognised by what answers, not by the provider's template (the owner's is `custom`): `GET /props` says
  `role: "router"`, at a loopback IP literal or `localhost` only, no redirect, no proxy. A model's process is the router's child started with
  `--alias <id>`; a router that is another user's gives null numbers.
- Speech and OCR engines are one program per request: there is nothing of theirs to stop, and while one holds graphics memory it is a `helper`
  row. KAgent keeps no long-running helper engine today.
- Numbers come from `/proc/<pid>/status` and nvidia-smi through the existing readers; for Ollama from its own `GET /api/ps` (swap is not said).
  A number that cannot be read is null, never 0. Reading never starts a router and never loads or wakes a model.
- `busy` of a reading: a request in flight, a running turn that uses the model, a model that is loading, a measurement, a download in Ollama.
  A router's slots are NOT asked by a reading (`/slots` resets the model's idle timer), only by Free, and only for a loaded model.

## 3. Free (`POST /api/resources/free {force?: bool}`)

- Every freeable entry that is not busy is let go: router models by `POST /models/unload`, Ollama models by `keep_alive: 0`, helper engines by
  their own stop. A program that runs one job (`helper`) is listed as skipped and is not signalled, also with `force`. The process ends, so its GPU memory, RAM and swap all come back. Then the daemon returns its free heap (`malloc_trim`, where there is one).
- A router model whose `/slots` cannot be read (no answer, `--no-slots`, not a list) is skipped: "KAgent cannot tell whether it is in use".
  `force` frees it.
- **Busy** (a turn, a request in flight, a slot that is processing, a download or a measurement) is skipped with its reason. `force: true`
  frees those too: the button asks a second time and names what is interrupted.
- A router itself is never stopped: the next request loads its model as usual. No unit is stopped or restarted. No signal is sent to a process KAgent did not start.
- Answer: `{freed: [{name, gpuMb, ramMb, swapMb}], skipped: [{name, why}], failed: [{name, why}], before, after}`; `before` and `after` are
  measured, not computed. One run at a time (409). It is written to the audit log.
- Swap of other programs needs root (`swapoff`) or their restart: KAgent does neither. The answer says how much swap is left and that it belongs to other programs.
- Owner only: refused for agent tokens, `/api/agent/*` and MCP; there is no tool for the model.

## 3a. A sleeping model is unloaded (automatic)

Observed 2026-12-29 (b13435, qwen4-35b-a3b): after `--sleep-idle-seconds` the model gave back its GPU memory (about 21 GB) but its process kept
4.57 GB of swap and 0.58 GB of RAM. `POST /models/unload` on the `sleeping` model ended the process: 4.7 GB of swap came back.

So sleeping is not free. A model with status `sleeping` on KAgent's own router, or on the owner's loopback router when KAgent used that model since
the daemon started, is unloaded by the daemon. Another program's model (KAgent never asked for it) is left alone. The status is read with `GET /models`
only (it keeps nothing awake), once after `idleMinutes` have passed since KAgent's last request to that router and then every 5 minutes while a model it used
is still listed as not unloaded; no timer runs when there is none. The status is read again right before the unload, and no unload is sent while a request
of KAgent is in flight. It follows `footprint.unloadIdle` (off: nothing is unloaded and the uses are forgotten). A use is a chat request (or, for
KAgent's own router, also a Load or a measurement); embeddings and decisions sent to the owner's router are not counted. In section 2 a sleeping model is `state: "sleeping"`, not busy, with its swap; Free lets it go.

## 4. The page

A card "GPU and memory" in System, Overview: one bar per GPU, swap, the list of `held`, and **Free GPU and memory**. The same button stands
in the Machine card of Local models. After a run it says what came back ("20.7 GB GPU, 5.7 GB RAM, 0.2 GB swap") and what was skipped and why. Nothing polls
while the card is not visible.

## 5. Tests

Fakes and temporary folders only: no network, no real llama-server, GPU or Ollama. Covered: the smallest request over a known window sends nothing
and falls back with the notice; a default window never blocks; the provider is not marked as failed; a busy model is skipped, forced it is freed; an
unknown server and a non-loopback router are never contacted; a reading loads nothing; one failure does not stop the rest; two runs at once give 409;
an agent token is refused; a sleeping model KAgent used is unloaded, one it never used and a loaded one are not, and nothing polls when no model is tracked.
