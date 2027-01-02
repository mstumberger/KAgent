# Spec: files, config and on-disk formats

## 1. Paths

| Name | Default | Override |
|---|---|---|
| config dir | `~/.config/kagent/` | `$KAGENT_HOME/config/` |
| data dir | `~/.local/share/kagent/` | `$KAGENT_HOME/data/` |
| token | `<config>/token` (0600, 32 random bytes hex) | |
| settings | `<config>/settings.json` (0600) | |
| providers | `<config>/providers.json` (0600) | |
| skills (user) | `<config>/skills/<name>/SKILL.md` | bundled: `<repo or /usr/share/kagent>/skills/` |
| sessions | `<data>/sessions/<id>.jsonl` + `<id>.meta.json`; images in `<id>.images/` (S46) | |
| audit | `<data>/audit.jsonl` | |
| agent tokens | `<config>/agent-tokens.json` (0600, atomic) | SHA-256 of each token only; `agent-integration.md` section 2 |
| changes | `<data>/changes/<id>.json` | |
| alerts | `<data>/alerts.json` (array, updated in place) | |
| router password | `<config>/router.secret` (0600) | |
| backups | `~/.local/share/kagent-backups/` (0700, beside the data dir; `backup.md`) | `$KAGENT_HOME/backups/`; `kagentd backup --to DIR` |
| heartbeat | `<data>/heartbeat` (written every 60 s) | |
| sentinel | `<data>/sentinel/{honeytokens.json, baseline.json, scan-state.json}` | `scan-state.json`: `{bootId, pkgStamp, usrAt, homeAt}`, when the setuid walks last ran (`footprint.md` section 4) |
| API port | 7878 | `KAGENT_PORT` (1024 and up), honoured only under `KAGENT_HOME` (the footprint test starts a daemon on a spare port) |
| daemon unit | `~/.config/systemd/user/kagentd.service` | a new unit has `MemoryHigh=1G`, `MemoryMax=4G`, `CPUWeight=80`, `TasksMax=4096`; an installed one is never rewritten at the start except its `ExecStart` and `WorkingDirectory` lines, and gets the limits only by the owner's click (`POST /api/footprint/unit`) |
| net | `<data>/net.sqlite` | |
| security checks | `<data>/seccheck/` (0700): `seccheck.sqlite` (0600) and `evidence/<2 hex>/<sha256>` (0600) | section 38, `security-checks.md` |
| usage | `<data>/usage.sqlite` | the counters of the providers (section 15) |
| memory vectors | `<data>/memory-vectors.json` | the vectors of memory search by meaning, one per memory, each naming the model that made it (`memory.md` section 9) |
| agent browser profile | `<data>/browser-profile/` | |
| screenshots | `<data>/screenshots/` | |
| logs | `<data>/logs/kagentd.log` (daily rotation, 7 files) | `RUST_LOG` |
| sealed audit | `<data>/audit.<UTC yyyymmddThhmmssZ>.jsonl` | the audit file sealed at `footprint.auditRotateMb`; never deleted (`footprint.md` section 7.5) |
| last sweep | `<data>/footprint-sweep.json` | the report of the last growth sweep (`footprint.md` section 7.2) |
| Ollama migrations | `<data>/migrations/ollama-<yyyymmdd-hhmmss>/` (0700): `plan.json`, `journal.jsonl` (write-ahead), `backup/` (0600 copies of settings.json, providers.json, preset-ids.json, shards.json and the profiles and workflows the run touched; kept until the owner deletes it), `report.json`; `<data>/migrations/ollama.lock` while a run is active | `local-models.md` section 13D |

All writes of JSON config are atomic (tmp + rename) and keep mode 0600.

## 2. settings.json

```json
{
  "schemaVersion": 1,
  "chatModel": "ollama::qwen2.5:7b-instruct",
  "fastModel": "",
  "liveModel": "",
  "liveVoice": "Kore",
  "permissionMode": "ask",
  "rules": [{"tool": "systemd", "prefix": "systemctl --user restart"}],
  "toolOverrides": {"shell": "ask"},
  "toolGroups": ["system","kernel","services","files","shell","hardware","skills","change","desktop"],
  "mcpToolGroups": ["system","kernel","services","files","hardware"],
  "privilege": "sudo",
  "maxIterations": 40,
  "silentRounds": 8,
  "approvalTimeoutSec": 600,
  "options": {"reasoningLevel": null, "maxOutputTokens": null, "temperature": null},
  "persona": {"name": "KAgent", "address": "", "language": "auto"},
  "startup": {"autostart": true, "greeting": {"enabled": true, "text": "", "spoken": false}},
  "voice": {"hotkey": "Meta+Space", "orbTheme": "orb", "pauseMedia": true},
  "desktop": {"editor": "", "projectRoots": []},
  "browser": {"port": 9333, "binary": ""},
  "watchers": {"enabled": true, "disabled": [], "quietHours": "23:00-07:00", "spoken": false},
  "sentinel": {"honeytokens": false, "persistenceWatch": true},
  "mikrotik": {"host": "", "user": "kagent-ro", "fingerprint": "", "flowPort": 2055, "honeypotIp": "", "trapUser": "", "https": false},
  "netguard": {"blocking": {"enabled": false, "defaultMinutes": 60, "maxDays": 7, "maxEntries": 200, "perMinute": 5, "perHour": 30}}
}
```
- Unknown keys are preserved on save (forward compatible), and said in a notice (section 2.1).
- `options.reasoningLevel` is no longer read (S41): the effort is chosen per conversation
  (`SessionMeta.reasoningLevel`, section 12). The field stays so that a value in an old file
  survives a load and a save, as `options.maxOutputTokens` does since S40.
- `permissionMode`: `read-only | ask | trusted`. `privilege`: `sudo | pkexec | none`.
- `rules`: the Always-allow rules of the tools other than `shell`. A rule of tool `shell` allows nothing
  since U3: the shell tool has the allow list (`allow-list.md`, stored in `<config>/allow-list.json`); the
  old shell rules were carried over once, the old value is in `<config>/allow-list-rules-backup.json`.
- `maxIterations`: the model requests one turn may make (`context.md` section 5). `silentRounds` (default 8, 0 to 100, 0 = off): after
  this many tool rounds in a row in one turn with no text to the owner, the daemon adds a note asking for one or two sentences on what
  the agent is doing and why (`agent-loop.md` section I.1). Shown with `maxIterations` in Settings -> Tools and permissions -> Limits. Not a key
  of the `settings` tool: the agent cannot turn off its own reminder.
- `toolOverrides`: tool -> `allow | ask | deny` (applied after mode, before rules;
  never relaxes PRIV/always_ask).
- `mcpToolGroups`: since the agent integration (v0.0.3) only the default of what an agent token may READ when
  `agents.allow.read` is empty (then the five groups above); the old route `POST /api/tools/:name/call` is gone. A call of an
  outside agent that is not read-only asks in every permission mode and is satisfied by no stored rule (`tools.md` section 0).
- `desktop.editor`: `""` (auto) or `vscode|kate|kwrite|idea|pycharm|webstorm|phpstorm|clion|studio|zed`
  (spoken names like "VS Code" accepted); unknown names rejected with 400.
  `desktop.projectRoots`: folders whose children are projects; empty = built-in list.
- `browser.port`: 1024-65535 (else 9333), read at startup. `binary`: empty = auto.
- `startup.autostart`: keep the systemd user unit `kagentd.service` in sync - when
  true the daemon (re)writes the unit from its own executable path, runs
  `systemctl --user daemon-reload` and `enable`s it (starts at next login; it never
  starts a second copy while one runs); when false the unit is disabled. User-level
  only, no sudo. Applied at daemon start and when the setting changes via the API.
- `startup.greeting.enabled`: after the HTTP listener binds, a desktop notification
  greets the user. `text`: custom text; empty = auto ("Good morning/afternoon/
  evening, <persona.address>. KAgent is up and watching."). `spoken` (default false): the
  same text is also said at the start of the voice session that `voice.listenOnStart`
  starts after login (`voice.md` section 14); a protected key of the `settings` tool.
- `persona.language`: `auto` (answer in the user's language), `sl`, `en`.
- Passwords/keys never live here. The MikroTik password is `<config>/router.secret` (0600), on the token
  guard's credential list; it was planned for Secret Service in S9 but never moved (G7 of the network guard,
  2026-12-05: the spec follows the code; moving it is a TODO item).
- `mikrotik.containment` (old, never read) is replaced by `netguard.blocking.enabled` (section 28); the old key is
  read only as that key's default when it is true.

### 2.1 A guard that cannot be read (`settings/guards.rs`)

A mistake in a file written by hand ends stricter, never looser, and the owner is told. The daemon starts, except where the table says so.

| In the file | What holds until it is corrected |
|---|---|
| `toolOverrides.<tool>` with a word that is not `allow`, `ask` or `deny` | `deny` for that tool. Case and spaces around the word do not count (`"Deny"` is `deny`, and nothing is said) |
| `toolOverrides` under a name no tool has | what it denies or asks for also holds for the tool whose name is one or two letters away; an `allow` counts for nothing |
| a key at the top level that is a misspelling of `permissionMode` | read-only mode at the start; the owner can change the mode on the screen |
| of `privilege` | `none` |
| of `toolOverrides` | what it denies or asks for holds next to the well written key, the stricter of the two; an `allow` in it counts for nothing |
| of `hooks`, or a `hooks` section that does not parse or validate | every tool call asks (`hooks.md` section 3); no hook of a damaged section runs, those of a well written section beside a misspelt key do |
| of `netguard`, or a `netguard` section that does not parse or validate | blocking at the router is off (also with the old `mikrotik.containment`); a section that does not parse has the detection defaults |
| a `remote` section that does not parse or validate | remote access is off |
| any other unknown key at the top level | not used, kept |
| `allow-list.json`: an entry with an unknown or damaged field | that entry matches nothing and stays in the file; the others hold (`allow-list.md` section 6) |
| an unknown `permissionMode`, `toolOverrides` that is no object of texts, a damaged value or a near misspelling in another typed section, a file that is not JSON | the daemon does not start |

- Two letters: the edit distance of `sections::closest`, case ignored.
- Each row but the last is a notice of the level `warn` with the key `guard:<file>:<key>`, sent to every page that connects (`notices.md`
  section 9). It names the file and the key, the known key when one is close, and what holds until then.
- A change through `PUT /api/settings` is checked as before. A `hooks` or `netguard` section that was damaged in the file does not stop the
  change of another setting; a change of the section itself is refused until the file is corrected, and so is a change of the hooks page.

## 3. providers.builtin.json (generated, read-only, shipped)

```json
{
  "schemaVersion": 1,
  "generatedFrom": "ZCode zcode-builtin.json revision <n>",
  "templates": [
    {"id": "anthropic", "name": "Anthropic",
     "api": {"type": "anthropic-messages", "baseUrl": "https://api.anthropic.com", "headers": {}},
     "keyUrl": "https://console.anthropic.com/settings/keys",
     "models": ["..."],
     "liveModels": [], "voices": []}
  ],
  "modelRules": [
    {"match": {"model": ".*glm-5.*"}, "config": {"contextWindow": 200000, "reasoningLevels": ["disabled","enabled"], "maxOutputTokens": 64000}},
    {"match": {"model": ".*", "apiType": "anthropic-messages"}, "config": {}},
    {"match": {"model": "glm-5\\.3", "apiType": "openai-chat-completions", "baseUrl": "https://opencode\\.ai/zen/go/v1/?"}, "config": {}},
    {"match": {"templateId": "opencode-go-chat", "model": "glm-5\\.3"}, "config": {"enabled": true}}
  ]
}
```
`api.type`: `anthropic-messages | openai-chat-completions | openai-responses | ollama-native`
(`ollama-native` = Ollama `/api/chat`, sends `options.num_ctx` = model contextWindow).
Rule precedence (lowest -> highest), same as ZCode: rules with only `model`; `model +
apiType`; `model + baseUrl (+apiType)`; `templateId + model` (exact model id, not regex);
then the personal model `config`. Within one precedence class, file order. Regex:
anchored, case-insensitive.

**ModelConfig fields** (all optional in rules, resolved with defaults):

| Field | Type | Default |
|---|---|---|
| `enabled` | bool | true |
| `contextWindow` | int | 128000 |
| `maxOutputTokens` | int | 8192 |
| `supportsToolCall` | bool | true |
| `supportsImage` | bool | false |
| `reasoningLevels` | string[] | [] (no reasoning option) |
| `reasoningPatches` | map level -> JSON object merged into the request body | per-API default (below) |
| `supportsLive` | bool | false |
| `supportsJsonSchema` | bool | false |
| `liveProtocol` | `gemini-live` \| `openai-realtime` | none |
| `replayReasoning` | bool: the model's earlier reasoning goes back as `reasoning_content` (chat completions only) | false; a llama.cpp server whose chat template keeps reasoning turns it on itself (`local-models.md` section 13E.3) |
| `requestPatch` | JSON object always merged into the body | {} |
| `roles` | string[] subset of `chat, fast, live, vision, embedding` | `["chat"]`, live models `["live"]` |

Per-API reasoning defaults when no patch: openai-chat -> `{"reasoning_effort": level}`
except `disabled` -> nothing; anthropic -> `disabled`: `{"thinking":{"type":"disabled"}}`,
`enabled`: `{"thinking":{"type":"adaptive"}}`, other: `{"thinking":{"type":"adaptive"},"output_config":{"effort":level}}`;
openai-responses -> `{"reasoning":{"effort":level}}`.

**Import script mapping** (`scripts/import-zcode-providers.py`): ZCode `modelRules ->
{match:{model}}`, `modelApiRules -> {match:{model, apiType}}`, `providerSiteRules ->
{match:{model, baseUrl, apiType?}}`, `templateModelRules -> {match:{templateId, model}}`;
config flattening: `properties.contextWindow -> contextWindow`,
`properties.inputFormat.supportsImage -> supportsImage`, `properties.supportsToolCall`,
`optionSpecs.reasoningLevel.values -> reasoningLevels`, `optionSpecs.maxOutputTokens.max
-> maxOutputTokens`, `optionSpecs.*.map` dropped. If a ZCode `map` is a plain dict
literal containing `reasoningLevel` as a value, render one patch per level into
`reasoningPatches` (try `json.loads` after substitution; skip on failure). Skip
templates with access type `zhipu-account` and `builtinProviderModelRules`.

**Extras** (`EXTRA_TEMPLATES` and `EXTRA_RULES` of the script, written by hand):
gemini, ollama, lmstudio, groq, mistral, `custom` ("Custom (OpenAI-compatible)":
`openai-chat-completions`, no base URL, no models; `name` and `baseUrl` are required
when it is added, `apiType` may be given) and `nvidia` ("NVIDIA":
`https://integrate.api.nvidia.com/v1`, three models). Site rules of `nvidia`:
`poolside/laguna-xs-2\.1` has a 262144 context window and
`nvidia/nemotron-3\.5-super-vl-120b-a12b` reads images (the values ZCode holds for
them); every other NVIDIA model takes the catch-all rule.

## 4. providers.json (personal, editable)

`schemaVersion` 3 since v0.0.3 (2026-11-28). A file below 2 has the roles of its old fetch corrected
once at load (models.md section 3, item 4). A file below 3 is migrated once at the daemon's start, after the keys are back from the
keyring (`ProviderStore::migrate`): the file is first copied to `providers.json.v2.bak` (0600, never over an older copy), the providers
made from the six templates `opencode-zen-chat`, `-messages`, `-responses`, `opencode-go-chat`, `-messages`, `-responses` become ONE
provider `opencode` ("OpenCode", base `https://opencode.ai/inference`) and, if the owner had Go, one `opencode-go` ("OpenCode Go", base
`https://opencode.ai/inference/go`), each only when the providers of its group hold the same key (providers with no key do not count;
different keys leave the group as it is, and the log says so). Rows are merged with the `apiType` of the provider they came from (the
first of a repeated id is kept), the keyring entries of the old ids are deleted, and the new provider stands where the first old one
stood in `order`. The daemon then rewrites every string of the settings that is a reference `<oldId>::<model>` to `<newId>::<model>`
(`chatModel`, `fastModel`, `fallbackModel`, `visionModel`, the compaction and screen watch models, all of them by walking the settings)
and the `model:` line of the subagent profiles in `<config>/agents/`; a reference whose model has no row in the new provider is kept as
it is and named in the log. Tasks hold no model. The migration is idempotent and deletes nothing it cannot map (`models.md` section 15.1).

Since 2026-11-29 the file may also have a top-level `credentials`: `{"<providerId>": [{"name": "work", "apiKey": "", "apiKeyRef": "secret-service"}]}`, the named keys of a
provider (`routes.md` section 4). It is left out when empty and the version does not change. A key is in the keyring under the id `<providerId>#<name>`
(label "KAgent provider gemini#work"); without a keyring it is in the file (0600). Deleting a provider deletes its credentials and their keyring entries.

```json
{
  "schemaVersion": 3,
  "order": ["ollama", "anthropic"],
  "providers": {
    "ollama": {
      "name": "Ollama (local)", "templateId": "ollama", "enabled": true,
      "api": {"type": "openai-chat-completions", "baseUrl": "http://127.0.0.1:11434/v1", "headers": {}},
      "apiKey": "",
      "models": [{"id": "qwen2.5:7b-instruct", "name": "", "enabled": true, "config": {}}],
      "modelsFetchedAt": "2026-11-23T10:00:00Z", "lastError": ""
    }
  }
}
```
- `api` also holds, when set: `auth` (`bearer`, `x-api-key` or `x-goog-api-key`: how the key travels; absent: by API type and address,
  `models.md` section 12) and `routing` (`opencode`: one base with a family of paths under it, section 15). A model entry also holds, when
  set: `apiType` (its own API, section 11) and `details` (what the provider's list said about it, section 14: `kind`, `recommendedApi`,
  `contextWindow`, `maxOutputTokens`, `image`, `tools`, `reasoning`, `inputPrice`, `outputPrice` in USD per million tokens, `free`, `gated`,
  `freeAnswered`). A file without them loads unchanged and is written without them.
- A model entry's `capabilities` also holds, when the owner set it, `tokenPrice`: what the model's tokens cost (`spend.md` section 1),
  `{"inputPerMTok": "8.00", "outputPerMTok": "40.00", "cacheReadPerMTok": "0.20", "cacheWritePerMTok": "10.00", "currency": "USD"}`:
  decimal text per million tokens, the two cache fields optional, unknown fields refused. A template (`providers.builtin.json`) may hold
  `tokenPrices`, model id to the same form (only `anthropic` has them, from documentation). No price is no price, never 0.
- A provider also holds, when set, `caching`: `anthropic`, `auto` or `off` (`context.md` section 6.1). Absent: `anthropic` for a
  provider made from the `anthropic` template or whose base URL's host is `api.anthropic.com`, else `auto`. Any other value fails
  the load of the file (the value is an enum). `anthropic` sends `cache_control` markers to an anthropic-messages model; `auto` and
  `off` send nothing.
- Provider id: template id, or `<templateId>-2`... when added twice; `^[a-z0-9-]{1,40}$`.
- After S9 `apiKey` is `""` and the key is in Secret Service (attributes
  `app=kagent, kind=provider, id=<providerId>`); `"apiKeyRef": "secret-service"` marks it.
- Masking in API output: keys shorter than 12 chars -> `****`; else first 3 + `...` +
  last 4.

## 5. Sessions

`<id>.meta.json`: `{id, title, createdAt, updatedAt, messageCount}` (SessionMeta in
`session.rs`). `<id>.jsonl`: one `Message` per line (protocol.rs, camelCase,
`role: user|assistant|tool`, `toolCalls[]`, `toolCallId`, `toolName`, `isError`,
`via`, `providerState`, and since S46 `images`). Title = first user line, 60 chars.
`providerState` of an anthropic-messages answer holds its thinking blocks
(`{"type": "thinking", "thinking", "signature"}`); a block without thinking content or
without a signature is never stored, and the adapter skips such a block when it builds
the next request (the API refuses an empty thinking block).

`images` (S46, `vision.md`): the images of a user message, at most 4, left out when empty:
`{id, mime: "image/png"|"image/jpeg", width, height, bytes, description?, readBy?}`. The
pixels are files, `<data>/sessions/<sessionId>.images/<id>.png|jpg`, each with an
`<id>.json` that holds its `ImageRef`; the folder is deleted with the session. `description`
and `readBy` (the vision model's id) are set once when the Brain cannot read images itself
and the vision model described it (`vision.md` section 2); the file is never rewritten for
them, they are in the message line.

## 6. Audit log (`audit.jsonl`, S6)

```json
{"seq": 12, "ts": "2026-11-23T10:00:00.123Z", "kind": "toolCall", "sessionId": "...",
 "data": {"callId": "...", "tool": "sysctl", "input": {...redacted}, "status": "ok", "summary": "...", "durationMs": 42, "outputSha256": "..."},
 "prev": "<hash of seq 11>", "hash": "<sha256 hex>"}
```
- `kind`: `toolCall | toolStart | approval | change | undo | alert | containment | start | stop | hook | telegram | agent | worklog | remote | seccheck`.
- A `toolStart` record (2026-12-30) is written right before a call runs, when its tool is not a read-only one or the call was judged a
  change; `shell` is such a tool, so a command that only reads has one too. It is `{callId, turnId, origin, tool, input, inputSha256}`
  (the redacted input as text, cut at 300 bytes, and the hash of all of it) with `originDetail` and `remote` as in `toolCall`. When it cannot be written the call is refused and
  nothing runs (`agent/calls/record.rs`). The `toolCall` record follows at the end; a `toolStart` without one means that the daemon ended
  while the tool worked. A read-only tool has the `toolCall` record alone. The cost is one more append (section "Writing" below: no wait for
  the disk) of about 500 bytes and 0.1 ms (measured in a debug build).
- A `seccheck` record (`security-checks.md` section 7): `{event, target, check, version, at, who}` before a run, the outcomes and finding counts after it;
  also a target added or removed, decoys made or removed, a finding accepted or reopened, the settings confirmed and the switches (`changed`, never an address or a
  name), an export, the self test, and a secret or an evidence piece read by a Paired device. With one behind it also `remote`, and `who` is `phone:<device id>`
  (`security-checks.md` section 22.3). Never evidence content, a token or a decoy path.
- A `remote` record (v0.0.4, `remote.md` section 13), session `owner`: `{event, device?: {id, name}, ...}` for the Gateway key, a pairing, a refused
  handshake count, a Remote session, a remote request that changes something, a Step-up given or refused, a revoke, a start of a mode (`public: true`: the
  warning was logged). A `toolCall`, `toolStart`, `change`, `undo` or `approval` record with a Paired device behind it also has `remote: {device, name, remoteSession}`, an
  `approval` then `stepUp: true|false`. Never a key, code, signature, push address, query or body.
- A `worklog` record (v0.0.3, `time-tracker.md` section 13.8), session `owner`: `{via: "owner window", action, issue, date, start, seconds,
  worklogId, result, commentChars}`; never the comment's text, never the credential.
- A `telegram` record (v0.0.3, bots.md section 10) is `{event: stranger | paired | pairing refused | approval, ...}` with the sender's id, the chat
  and the type of the update; never the text of a message.
- A call of a mailbox watch's reader (v0.0.4, `mail-watch.md` section 7 rule 7) is a `toolCall` record of the session `mail-watch` with
  `{origin: "mail", watch, tool, status, made}` and nothing else: no input, no summary, no word of the mail.
- A `toolCall` record's `data` carries `origin` (v0.0.3): `chat`, `voice`, `telegram` (a turn started by the owner's message there) or `agent` (a call
  of an outside agent through MCP, session `mcp`). The `approval` record's `via` is as
  before; the card of an `agent` call has a summary that starts "Outside agent (MCP): ".
- An `approval` record's `data`: `{requestId, tool, summary, decision, via}`; `via` says
  how the card was answered (v0.0.2): `click` (the web UI or the API, also Cancel plan),
  `voice`, `telegram`, `rule` (a policy, such as a task's `onApproval: deny`), `timeout`
  (`approvalTimeoutSec` passed), `cancel` (the turn was stopped while the card waited).
- `hash = sha256(prev + "\n" + canonical_json(record without hash))`; canonical =
  keys sorted, no whitespace. First record `prev = "0"*64`, kind `start`.
- Redaction: input fields named `password|apiKey|token|secret|content` are replaced by
  `"<redacted:sha256-prefix>"`; full tool output is not stored (only its sha256).
- `verify` returns the first broken seq or OK + count.
- Writing (v0.0.2): the record is built, written as one line and `prev` advanced under
  one lock, so records written at once still chain; the `fsync` runs on a thread of its
  own (`audit-sync`, requests that queued up share one), never on the caller's thread.

## 7. Change journal (`changes/<id>.json`, S8)

```json
{"id": "chg_20261123_100000_ab12", "ts": "...", "sessionId": "...", "callId": "...",
 "tool": "sysctl", "summary": "sysctl vm.swappiness=10 (persist)",
 "op": {...priv request...}, "undo": {...priv request or user-level undo...},
 "privileged": true, "status": "applied|failed|undone|undo_failed",
 "before": {"measure": "..."}, "after": {"measure": "..."}, "undoneAt": null}
```
User-level (non-priv) undos use `{"kind": "user", "action": "restore_file", "path": "...", "backup": "<data>/changes/<id>.bak"}`
or `{"kind":"user","action":"command","argv":[...]}`.
A calendar change (S45, tool `calendar_change`) is recorded with `op` `{"kind":"user","action":"calendar","op":"add|update|delete","calendar","eventId"}` and `undo`
`{"kind":"user","action":"calendar","step":"delete","calendar","id"}` (of an add),
`{"..., "step":"patch","calendar","id","fields":{<old values, null where the field did not exist>}}` (of an update) or
`{"..., "step":"insert","calendar","event":{<the stored copy>}}` (of a delete). The key is `step`, not `op`: a record with an `undo.op` is a root-helper request. `undo_change` asks the handler registered for the `action` (`ToolServices.undo`); the module is that handler for `calendar` and refuses when the calendar is no longer switched on.

## 8. Alerts (`alerts.jsonl`, S13) - see `alerts.md` for the model.

## 9. Sentinel (S14)

`honeytokens.json`: `[{"path": "...", "inode": 123, "kind": "aws|ssh|kdbx|env", "createdAt": "...", "marker": "kagent-ht-<random>"}]`.
`baseline.json`: `{"takenAt": "...", "items": {"authorized_keys": ["sha256..."], "units": ["name@scope"], "timers": [...], "crontabs": {"user": "sha256"}, "suid": ["/usr/bin/..."], "ldPreload": "sha256|absent", "modules": [...], "sudoersD": {"file": "sha256"}, "pamD": {"file": "sha256"}}}`.
`scan-state.json`: `{"bootId": "...", "pkgStamp": 1795000000, "usrAt": 1795000000, "homeAt": 1795000000}` (unix seconds): the boot and the package-database stamp the last walk of
`/usr` and `/opt` saw, and the times of the last walks of `/usr /opt` and of `/home` (`sentinel/scan_gate.rs`). No settings key was added by the footprint work.
Re-baseline only by explicit owner action (`POST /api/sentinel/rebaseline`), never
automatically after an alert.

## 10. net.sqlite (S15)

```sql
CREATE TABLE devices(mac TEXT PRIMARY KEY, first_seen INTEGER, last_seen INTEGER, last_ip TEXT, hostname TEXT, vendor TEXT, note TEXT);
CREATE TABLE flows_5m(bucket INTEGER, src TEXT, dst TEXT, dport INTEGER, proto INTEGER, bytes INTEGER, packets INTEGER,
  PRIMARY KEY(bucket, src, dst, dport, proto));
CREATE TABLE dest_seen(src TEXT, dst TEXT, first_seen INTEGER, PRIMARY KEY(src, dst));
CREATE INDEX flows_src ON flows_5m(src, bucket);
```
Retention: delete `flows_5m` older than 14 days hourly. `bucket` = unix time / 300 * 300.

The network guard adds (`network-guard.md` section 8; additive, `CREATE TABLE IF NOT EXISTS`):
```sql
CREATE TABLE guard_blocks(id TEXT PRIMARY KEY, list TEXT, target TEXT, router_id TEXT, reason TEXT, alert_id TEXT,
  by TEXT, created INTEGER, expires INTEGER, ended INTEGER, end_reason TEXT);          -- N1
CREATE TABLE guard_lists(kind TEXT, value TEXT, note TEXT, created INTEGER, PRIMARY KEY(kind, value));   -- N1
CREATE TABLE dns_names(addr TEXT, name TEXT, last_seen INTEGER, PRIMARY KEY(addr, name));             -- N2
CREATE TABLE dns_queries(device TEXT, name TEXT, qtype INTEGER, ts INTEGER);                           -- N9
```
`guard_blocks.by`: `click`, `voice`, `agent` (a tool call the owner approved) or `undo`; `end_reason`: `expired`, `unblocked`, `gone`,
`removed-all` or `failed` (a block the router refused: kept for the rate limit). Retention: ended blocks 90 days, `dns_names` `netguard.retentionDays.names` (7), `dns_queries` `netguard.dns.retentionHours`
(24, at most 200,000 rows); the file is capped at 200 MB (oldest flow buckets pruned first).

## 11. Phase 4 paths, settings and files (S17-S33)

### Paths added

| Name | Path |
|---|---|
| imported skills | `<config>/skills-imported/<name>/` (a directory, or a symlink to a skill elsewhere) |
| skill sources | `<config>/skill-sources.json` (0600): `{schemaVersion, sources: [...], imports: [{name, source, path, hash}]}`; clones under `<data>/skill-sources/<id>/`; copies are staged in `<config>/skills-imported.staging/` |
| skill usage | `<data>/skill-usage.json`: `{"<name>": {"uses": 3, "lastUsed": "<rfc3339>"}}` |
| memory | `<config>/memory/{MEMORY.md, user.md, machine.md, <topic>.md}` (`memory.md`) |
| subagent profiles | `<config>/agents/<name>.md` (`agents.md`) |
| plans | `<data>/plans/<sessionId>-<n>.md` |
| widgets | `<data>/widgets/<sessionId>/<n>.html` |
| background output | `<data>/task-out/<taskId>.log` |
| saved big results | `<data>/task-out/<session id>/<call id>.txt` (0600, folder 0700): a tool result over 8,000 bytes after redaction (`context.md` section 4.7); removed with the session |
| answer facts | `<data>/answers/<child session id>.json` (0600, folder 0700): what a subagent's answer held of its profile's output contract (`agents.md` section 12); removed with the session |
| Telegram pairing | `<config>/telegram.json` (0600): `{botUsername, chatId, userId, firstName, pairedAt}` (the owner's private chat and user id), `<config>/telegram-strangers.json` (0600, `{count, last}`); token in Secret Service (`app=kagent, kind=telegram, id=bot`), file fallback `<config>/telegram.secret` (0600) when `KAGENT_HOME` is set |
| Brave Search key | Secret Service (`app=kagent, kind=search, id=brave`), same file fallback `<config>/search.secret` |
| Google Calendar connection (S45) | Secret Service (`app=kagent, kind=calendar, id=oauth`), file fallback `<config>/calendar.json` (0600) when `KAGENT_HOME` is set or no keyring answers: one JSON text `{"clientSecret", "refreshToken", "account"}`. The access token is never stored. `calendar.md` section 1 |
| a secret typed for the agent (v0.0.4, `secret-request.md`) | Secret Service (`app=kagent, kind=agent-secret, id=<name>`), **no file fallback**: without a keyring it is refused |
| Jira token (K4) | Secret Service (`app=kagent, kind=jira, id=time-tracker`), file fallback `<config>/jira.secret` (0600), kept with the origin it was entered for |
| Google Maps key (S45) | Secret Service (`app=kagent, kind=maps, id=places`), file fallback `<config>/maps.secret` (0600) |
| MCP sign-in (C2d) | Secret Service (`app=kagent, kind=mcp-oauth, id=tokens`), file fallback `<config>/mcp-oauth.secret` (0600) when `KAGENT_HOME` is set or no keyring answers: one JSON text `{<server>: {mcpOrigin, approved, authLocal, meta, client, tokens}}`. `mcp-client.md` section 9.8 |
| calendar state (S45) | `<data>/calendar-state.json`: where `calendar.home` was resolved to (`homeFor`, `homeLatLng`), the language last used (`lastLanguage`), the last morning report (`lastReport: {at, text, sent}`), the day it was delivered or given up (`reportDay`), the one-time "no report" notice (`toldSkip`) and the report that waits for a voice session (`spoken: {day, text}`) |

### Settings sections added

New keys are typed sections read with `Settings::section::<T>()` (`foundations.md`
section 3): defaults for missing fields, unknown keys preserved, typos rejected.

```json
{
  "skills": {"disabled": [], "indexBudgetChars": 3000},
  "memory": {"enabled": true, "recallCount": 3, "recallChars": 1500, "embeddingModel": ""},
  "compaction": {"enabled": true, "thresholdPct": 80, "maxContextTokens": 200000, "maxContextTokensPaid": 100000, "bigResultsToFile": true, "unchangedReads": true, "repeatNote": true, "restoreFiles": true},
  "voice": {"brain": "live", "toolGroups": ["desktop", "tasks", "system"], "context": true, "vocabulary": true, "pauseMedia": true, "announceCards": true, "volume": 100, "listenOnStart": false, "listenOnStartIdleMinutes": 10, "engine": "live", "sttProvider": "", "sttModel": "", "sttUrl": "", "ttsProvider": "", "ttsModel": "", "ttsVoice": "", "ttsUrl": "", "elevenlabsRegion": ""},
  "browser": {"port": 9333, "binary": "", "backend": "own", "attachProfile": "", "attachTrust": "strict"},
  "tasks": {"onApproval": "deny", "deliver": ["desktop", "session"], "timeoutMin": 30, "maxConcurrent": 2},
  "telegram": {"enabled": false, "notifyAlerts": true, "forwardApprovals": false, "approvalForwardSec": 20, "allowPrivileged": false, "notifyRuns": true, "pinRunMessage": true, "voiceReplies": "whenSpoken", "notifyUnanswered": false, "unansweredAfterMin": 15},
  "calendar": {"enabled": false, "clientId": "", "calendars": ["primary"], "defaultCalendar": "primary", "defaultDurationMin": 60, "home": "", "travelMarginMin": 10,
               "report": {"enabled": true, "weekdays": "07:45", "weekends": "09:00", "spoken": true, "telegram": true, "tomorrow": true, "tasks": true, "leaveBy": true}},
  "subagents": {"maxConcurrent": 4},
  "search": {"engine": "duckduckgo", "searxUrl": ""},
  "hooks": {"events": {}}
}
```

| Key | Values |
|---|---|
| `skills.disabled` | names (not paths) hidden from the prompt and from `load_skill` |
| `skills.indexBudgetChars` | 500..20000 |
| `memory.recallCount` | 0..8; `memory.recallChars` 0..8000 |
| `compaction.thresholdPct` | 50..95 |
| `compaction.maxContextTokens` | 0 (no cap) or 32768..4000000: the soft line works on at most this much of a model's window (`context.md` section 4.2); the default 200000; trimming keeps the real window |
| `compaction.bigResultsToFile` | default true: a tool result over 8,000 bytes is saved to `<data>/task-out/<session id>/<call id>.txt` (0600, the folder 0700) after redaction and the model gets the first 2,000 bytes, the last 500 and a pointer for `read_file` (`context.md` section 4.7); false: the old head-and-tail cut |
| `compaction.unchangedReads` | default true: a `read_file` of the same range of a file with the same size and mtime, whose earlier result is still in the request in full, answers "unchanged" (`context.md` section 4.8) |
| `compaction.repeatNote` | default true: the third identical read-only call of a turn whose two earlier answers were the same is not run and gets a note (`context.md` section 4.9) |
| `compaction.maxContextTokensPaid` | 0 (no cap) or 32768..4000000, default 100000: the cap used instead of `maxContextTokens` when the model of the request has a price greater than zero (the price in use, in any currency, `spend.md` section 1); a model with no price or a local one keeps `maxContextTokens` (`compaction.md` section 1) |
| `compaction.restoreFiles` | default true: right after a summary the three files the session read or wrote last that an open todo item or the task note still names are read again (redacted, at most 5,000 tokens each) and given as one note (`compaction.md` section 9); false: nothing is added |
| `voice.brain` | `live` (the default) \| `auto` \| `routed` (`voice.md`); `voice.toolGroups` = groups declared to the live model in `live` and `auto` (unknown names are refused with 400 and on load; `[]` is no tools); existing keys `voice.hotkey`, `voice.orbTheme` stay untouched |
| `voice.announceCards` | default true: a card raised by another origin (an outside coding agent, a subagent, a workflow worker, a scheduled task) is said once in an open `live` or `auto` voice session and answered by voice by its id (`voice.md` section 12, amendment 2026-11-29); false: nothing is said and such a card is answered on the screen only. A free key of the `settings` tool |
| `voice.listenOnStart` | default false: after login the daemon opens its window and a live session starts by itself (`voice.md` section 14); `voice.listenOnStartIdleMinutes` 1..120, default 10: such a session ends after this long without speech (else 400, and refused on load). Both are protected keys of the `settings` tool |
| `voice.audio` | `page` (default) \| `daemon`: who records the microphone and plays the answer of a voice session; `voice.micDevice`, `voice.speakerDevice` (a PipeWire node name, `""` = the default, at most 200 characters, no control character, no leading `-`), `voice.echoCancel` (default true). All four are protected keys (`voice-audio.md`) |
| `voice.volume` | 0..100, default 100: the loudness of KAgent's own speech, the playback gain of the page (`voice-control.md` section 2); not the system volume (that is the `audio` tool). Above 100 is refused with 400 |
| `browser.backend` | `own` \| `attach`; `browser.attachProfile` = user data dir of the browser to attach to, empty = first found (`browser.md`); it must be an absolute path or start with `~/` (else 400, and refused on load); `browser.attachTrust` `strict` \| `normal` |
| `tasks.onApproval` | `deny` \| `wait`: default policy for unattended runs (`automations.md`) |
| `tasks.timeoutMin` | 1..1440; `tasks.maxConcurrent` 1..8; `tasks.deliver` only `desktop`, `session`, `telegram` (outside these: 400, and refused on load) |
| `voice.engine`, `voice.sttProvider`, `voice.sttModel`, `voice.sttUrl`, `voice.ttsProvider`, `voice.ttsModel`, `voice.ttsVoice`, `voice.ttsUrl`, `voice.elevenlabsRegion` | `voice-providers.md` section 4: the engine (`live`, `pipeline`) and the speech providers. The engine, the providers, the two addresses and the ElevenLabs region are protected keys of the `settings` tool; a provider that does not do its kind, an address that is not http(s) with a host, a region outside `""`, `us`, `eu`, `in`, `sg`, or an ElevenLabs voice id that is not 1 to 64 of `A-Za-z0-9_-` is 400 and invalid on load. The keys of the providers are not settings: the keyring, kind `voice`, or `<config>/voice-<id>.secret` (0600) |
| `telegram.*` | `bots.md`; `approvalForwardSec` 5..600; `voiceReplies` (`whenSpoken` default, `always`, `never`): the answer also as a voice note (bots.md section 3.1); `notifyRuns`: runs started elsewhere are followed in the chat (bots.md section 12); `pinRunMessage` (default on): the live message of a run is pinned while it goes (bots.md section 12); `notifyUnanswered` (default off) and `unansweredAfterMin` (15, 1..1440): one content-free line for a card nobody answered (bots.md section 4.1; the ids told are in `<config>/telegram-unanswered.json`, 0600); the whole section is protected from the `settings` tool |
| `voice.whisperProgram`, `voice.piperProgram` | `local-speech.md` section 4, default `""`: the absolute path of the `whisper-cli` the owner installed and of the `python3` of an environment with `piper-tts`. Absolute, at most 1000 characters, no control character, else 400 and invalid on load; the full check (owner, rights, the sandbox's grant rules) runs before every run. Protected keys of the `settings` tool. With `sttProvider` `local-whisper` the model must be one of `base`, `tiny`, `small`, `medium`; with `ttsProvider` `local-piper` the voice one of `sl_SI-artur-medium`, `en_US-lessac-medium` |
| `calendar.*` | `calendar.md` section 2. `defaultDurationMin` 5..1440; `travelMarginMin` 0..120; `report.weekdays` and `report.weekends` are `HH:MM` or `""`; `defaultCalendar` must be one of `calendars`; an unknown key is refused (`deny_unknown_fields`, also in `report`). `calendar.enabled` and `calendar.clientId` are protected keys of the `settings` tool; `calendars`, `defaultCalendar`, `defaultDurationMin`, `home`, `travelMarginMin` and `report.*` are free. A read-only default is refused when an event is added, not on save. The first successful connection sets `enabled` and adds the group `calendar` to `toolGroups` and `voice.toolGroups` |
| `subagents.maxConcurrent` | 1..8 |
| `search.engines` | the ordered chain `web_search` tries: a list of `duckduckgo`, `brave`, `searxng`, `reader`, each at most once (`web.md` section 3.1). Absent (`null`): derived from `search.engine`, that engine and then `duckduckgo` and `reader`; `[]` is search off; a repeat or `none` is 400. Protected for the `settings` tool |
| `web.reader` | boolean, default `true`: the reader may run (`web.md` section 8). `web.readerSites`: hosts (lowercase, with a dot, no scheme, port or path, at most 50) that `web_fetch` always reads through the reader; a subdomain counts. Both protected for the `settings` tool. The reader's files: the profile `<data>/reader-profile`, the warmed sites `<data>/reader-sites.json` (`{sites: [{host, at}]}`) |
| `search.engine` | `duckduckgo` \| `brave` \| `searxng` \| `none` (`web.md`; the old single setting, ignored once `search.engines` is set); `search.searxUrl` is empty, or an http or https address without a password (else 400, and refused on load); the Brave key is set with `PUT /api/web/brave-key`, not here |
| `hooks.events` | `hooks.md` |

`PUT /api/settings` merges objects recursively; `toolGroups` with an unknown name and
`toolOverrides` with a value other than `allow`/`ask`/`deny` are rejected with 400
(`null` instead removes that tool's override, which a merge cannot do).
`toolGroups: []` means all groups.

`knownToolGroups` is the list of default tool groups the file has seen. At every load a default group that is not in it is switched on once
(added to `toolGroups`, unless that is `[]`) and written into it; a group in it that `toolGroups` lacks was switched off by the owner and stays
off. A file with no such key (written before it existed) is taken to have seen the nine original groups. A new file is written with every
current default group already seen, so a group the owner switches off before the first migration is not switched on again. A group added to
the defaults later (`coders`) therefore arrives in an old file as one switch-on and never again. `calendar` and `router` are not defaults:
the first is added when the calendar connects, the second is the owner's choice.

### Hook (in `hooks.events.<Event>[]`)

```json
{"id": "hook_1a2b3c4d", "event": "PreToolUse", "matcher": ["shell", "write_file"],
 "command": "/home/me/bin/notify-hook", "args": ["--quiet"], "shell": "",
 "timeoutMs": 5000, "async": false, "enabled": true}
```
`id` is assigned by the daemon (`POST /api/hooks`) and required in the file; `event`
is required and is the key the record sits under; `enabled` absent = on; `args` cannot
be used with `shell`; `shell` is one program, run as `<shell> -c <command>`; `matcher`
absent = every tool; `command` is an executable path or name resolved through `PATH`
when `shell` is empty; `timeoutMs` 100..60000. Unknown keys are rejected.

### Session meta fields added (all optional, default empty)

```json
{"origin": "chat", "parent": null, "summary": null, "summaryUpto": null,
 "todo": [{"content": "Check disk", "status": "in_progress", "priority": "medium"}],
 "planning": false, "approvedPlan": null}
```
`origin`: `chat | voice | task | alert | telegram | subagent | run | mail`. `summary` + `summaryUpto`
come from compaction (`compaction.md`), `approvedPlan` from plan mode (`plan-todo.md`):
`{"path": "<data>/plans/<sessionId>-<n>.md", "text": "<the plan>", "approvedAt": "<RFC 3339>"}`
once a plan was approved; `n` is the first number the session has not used. It is
cleared when the plan expires (`plan-todo.md` section 2).

### Coding agents (S35-S39; `coders.md`)

Settings section `coders`, typed like the others:

```json
"coders": {"defaultProfile": "claude-edit", "timeoutMin": 60, "launchesPerMinute": 6,
  "loginShell": false, "claudeBinary": "", "codexBinary": ""}
```

| Key | Values |
|---|---|
| `coders.defaultProfile` | a profile name (`^[a-z0-9][a-z0-9-]{0,63}$`, never `in-place`: reserved for the rule key of `coders.md` section 8.1), default `claude-edit`; a name that is no profile when `coder_run` runs is an error of the call, not of the settings |
| `coders.timeoutMin` | 1..1440 |
| `coders.launchesPerMinute` | 1..30 |
| `coders.loginShell` | boolean: the tool runs through a login shell (`coders.md` section 1) |
| `coders.research` | boolean, default `true`: machine research by Claude Code (`coders.md` section 14); off, a research run is refused before its card |
| `coders.researchPerDay` | 1..100, default 10: research runs a local day, counted in `<data>/coders/research-count.json` (`{"day", "count"}`) over restarts |
| `coders.claudeBinary`, `coders.agyBinary`, `coders.opencodeBinary`, `coders.codexBinary` | empty (the name on `PATH`) or an absolute path (else 400, and refused on load); `codexBinary` from S36 |
| `coders.worktree` | boolean (S38; default true): an `edit` run in a project that is the root of a git repository with a commit works in its own worktree (`coders.md` section 8.1) |
| `coders.notifyDesktop`, `coders.notifyTelegram` | boolean (S38; default true and false): the channels of the notice at a run's end (`coders.md` section 8.4) |
| `coders.maxWorktrees` | 1..50 (security review 2026-12-18; default 10): a project with this many coder worktrees gets no new one, the call is an error that says how to list and remove them (`coders.md` section 8.1); else 400, and refused on load |
| `coders.notifyAfterMin` | 0..120 (S38; default 2): a run that ended `done` is noticed after at least this many minutes, 0 always; a failure always; else 400, and refused on load |

Every `coders.*` key is protected in the `settings` tool (`settings_tool/keys.rs`). There is no key
that skips a tool's own permission checks; that flag belongs to a profile file the owner makes (S36).

Paths: a run record `<data>/coders/<childId>.json` for each running coder run (`id`, `pid`, `startedAt`,
`daemonPid`, `parent`, `title`, `profile`, `project`, `command`), removed when it ended (`coders.md`
section 2); the profiles of the owner
`<config>/coders/<name>.json` (S36, typed; `coders.md` section 3.1), a folder protected like `<config>/agents`. A profile may not be named `in-place` (reserved for the rule key, `coders.md` section 8.1): such a file is refused with its reason. `$CODEX_HOME/auth.json` (else `~/.codex/auth.json`) is the Codex tool's own login file: KAgent never opens it and the agent may not read it (`token-guard.md` section 1).

Session meta: the session of a coder run carries `coder`; every other session has none (`tool` is
`claude`, `agy` or `opencode`; `sessionId` is the tool's own conversation id, set when its stream says it):

```json
"coder": {"tool": "claude", "sessionId": "<the tool's own conversation id>",
  "profile": "claude-edit", "project": "/home/me/code/app", "resume": null}
```
`resume` (S37): the whole id of the conversation the run continues (`coders.md` section 7.3), else null; a resumed run has that id as
`sessionId` from its start.
S38 adds `worktree` (the run's folder `<project>/.kagent/worktrees/coder-<tag>`, or null), `branch` (`kagent/coder/<tag>`, or null),
`base` (the commit it started from, or null), `dirtyProject` (boolean) and `review` (the `CoderReview` of api.md section 6, or null until
the run ended; `coders.md` section 8.3). All optional: a meta file from before loads.

## 12. Phase 6 session fields (S41-S43)

S41 opens this section; S42 and S43 add their fields. All are optional (`#[serde(default)]`),
so a meta file from before loads.

```json
{"id": "...", "title": "...", "createdAt": "...", "updatedAt": "...",
 "model": "anthropic::claude-opus-4-6", "reasoningLevel": "high",
 "planning": false, "approvedPlan": null}
```

| Field | Meaning |
|---|---|
| `model` | a model ref `<providerId>::<modelId>` the conversation chose, or `null`: the default chat model answers |
| `reasoningLevel` | one of the levels the answering model offers (`effective.reasoningLevels`), or `null`: nothing is sent and the provider's own default applies |
| `project` | (S42) the folder attached to the conversation: an absolute canonical path, or `null` |
| `pinned` | (S42) the session stands in the section "Pinned" of the sidebar; default `false` |
| `imagesNoticeShown` | (v0.0.3) the composer showed "Images are sent to <provider>." in this session; default `false` |

- The session of a subagent never has either: the route refuses it and the child is made
  with none. Voice, tasks, alerts and Telegram keep the default unless the session has a choice.
- A choice that cannot be used when a turn starts (the provider or model was switched off
  since) makes the default answer, and a `notice` says why.
- The last choice of the owner is in the browser, not in a file: localStorage `kagent.picker` =
  `{"model": "<ref> or null", "reasoningLevel": "<level> or null"}`; a new conversation
  starts with it.
- S42: a subagent has the `project` of its parent and is never pinned. The browser
  remembers the sidebar, not the daemon: localStorage `kagent.sidebar` =
  `{"view": "projects" | "recent", "collapsed": boolean, "closed": ["<path>", ...]}`.

## 13. config/local-models.json (S47, shipped, read-only)

The list of recommended local models (`local-models.md` section 2), compiled into the daemon with
`include_str!` and parsed with `deny_unknown_fields`, so a typo fails the first start and the unit test.

```json
{"schemaVersion": 1, "models": [
  {"id": "gemma3:4b", "name": "Gemma 3 4B", "jobs": ["vision", "chat"], "sizeMb": 3300, "vramMb": 4500,
   "context": 8192, "tools": false, "languages": ["en", "sl"], "note": "...", "engine": "ollama"}]}
```

`id` is unique and, for `engine: "ollama"`, the name Ollama pulls. `jobs` is a non-empty list of `chat`,
`vision`, `embedding`, `stt`. `vramMb` is what the model needs loaded with `context`. `tools` is whether it
calls tools reliably. `engine` is `ollama` (downloadable) or `whisper` (listed only, no Download). The sizes
and memory numbers are hand-kept estimates, checked against Ollama's library when the list is updated with a
release. No new key in `settings.json`: the page saves `chatModel`, `fallbackModel` and `visionModel`, which
exist.

## 14. settings.screenWatch (S48)

```json
"screenWatch": {"enabled": true, "cloudConfirm": false, "telegram": false, "defaultMinutes": 20, "everySec": 10}
```

Typed section (`screen_watch/settings.rs`, `deny_unknown_fields`, a typo is refused with the suggestion like the other sections).
`enabled`: off refuses `screen_watch start` (a running watch goes on). `cloudConfirm`: a hit is confirmed by the cloud vision
model of the `screen` tool with the one frame of the hit before it is reported; never a model on this machine or network.
`telegram`: a hit and the end of a watch also go to the paired chat. `defaultMinutes` 1..=120 and `everySec` 5..=60 are what a `start`
without them gets; out of range makes the file invalid. Protected keys of the `settings` tool: `screenWatch.cloudConfirm` and
`screenWatch.telegram` (they let a frame, or words about it, leave the machine); the other three are free. "Local" is decided by
`screen_watch::vision::is_local_url`: the provider's base URL is a loopback, private (10/8, 172.16/12, 192.168/16, fc00::/7) or
link-local address, or `localhost`; a host name that needs a lookup counts as not local.

`<data>/screen-watch.json` exists only while a watch runs: the watch as JSON (id, session, goal, target, window title, times, last
note). It holds no image and is deleted when the watch ends.

## 15. usage.sqlite and settings.usage (v0.0.3)

Spec: `usage.md`.

`<data>/usage.sqlite` (WAL), one table, created at the first start:

```sql
usage(win TEXT, start TEXT, provider TEXT, model TEXT, source TEXT, requests INTEGER, input_tokens INTEGER, output_tokens INTEGER,
      cost_micro INTEGER DEFAULT 0, costed INTEGER DEFAULT 0, PRIMARY KEY(win, start, provider, model, source)) WITHOUT ROWID
```

`cost_micro` is the cost the answers reported, in millionths of a dollar, and `costed` how many of the requests reported one (a file of before
gets the two columns at open); both stay 0 for a provider that reports no cost (`usage.md` section 9).

`cache_read_tokens` and `cache_write_tokens` (INTEGER DEFAULT 0, since 2026-12-12; a file of before gets the two columns at open and its old
rows keep 0): the part of `input_tokens` the provider read from its prompt cache and the part it wrote to it (`context.md` section 6.4).
`input_tokens` stays the whole prompt; the uncached part is `input_tokens - cache_read_tokens - cache_write_tokens`.

`currency` (TEXT DEFAULT '', since 2026-12-12), `estimated` and `unpriced` (INTEGER DEFAULT 0): the currency of `cost_micro`, which now
holds what an answer reported or else the estimate from the model's price; the requests whose cost is an estimate; the requests whose
cost is unknown (no price). A file of before gets the three columns at open, and its rows with a reported cost get `USD` (`spend.md`
section 2.2). The table `model_spend(day, conversation, currency, micro, requests, estimated, unpriced)`, primary key `(day,
conversation, currency)`: what each top-level conversation spent per local day (`spend.md` section 2.3); rows older than 13 months go
with the counters'. `usage.sqlite` and its `-wal` and `-shm` are protected files of the file tools (`hooks.md` section 5).

`win` is `minute`, `day` or `month`; `start` is the window in the machine's local time (`YYYY-MM-DDTHH:MM`, `YYYY-MM-DD`,
`YYYY-MM`); `source` is `chat`, `voice`, `subagent`, `task` or `other`. Each answer that ended well adds one request and its
tokens to the three windows it falls in. Rows older than 13 months are deleted at start. When the file cannot be opened the
counters are kept in memory and a warning is logged.

`settings.usage` (a typed section, free for the `settings` tool): `knownLimits`, a map from a provider id to a list of
`{window, unit, total}` (`window`: `minute`, `day`, `month`; `unit`: `requests`, `tokens`; `total`: 1 to 1000000000000; one
limit for each window and unit of a provider). Unknown keys and values are refused (`deny_unknown_fields`). KAgent counts its own
requests and tokens of the current window against each and shows them with `source: "kagent"`. Never prefilled. `reservePct` (0 to 50, default 10, free for the `settings` tool): the share of each limit that
unattended work (source `task` or `subagent`) leaves to the owner's own turns (`usage.md` section 12).

## 16. tickets/<id>.json (v0.0.3)

Spec: `tickets.md`. `<data>/tickets/<id>.json`, mode 0600, one file per project, written atomically (a temporary file in the same
folder, then rename). `<id>` is `inbox`, or `<folder name, [a-z0-9-], at most 24>-<8 hex of the sha-256 of the path>`.

```json
{"project": "/home/me/code/kagent", "prefix": "KA", "next": 13, "tickets": [
  {"key": "KA-12", "project": "/home/me/code/kagent", "title": "...", "description": "markdown", "state": "todo", "priority": "none",
   "labels": [], "parent": null, "links": [{"kind": "range", "value": "master..v0.0.3", "label": ""}], "assignee": null, "doneWhen": [],
   "notes": [{"at": "...", "by": "owner", "text": "..."}], "history": [{"at": "...", "by": "owner", "what": "created"}],
   "createdAt": "...", "updatedAt": "..."}]}
```

`next` only grows, so a key is never reused after a delete. The prefix is fixed when the file is made. `state` is `backlog`, `todo`,
`in_progress`, `in_review`, `done`, `dropped`; `priority` `none`, `low`, `medium`, `high`, `urgent`; a link `kind` `conversation`,
`commit`, `range`, `url`. A file that cannot be read is skipped with a warning and never overwritten. There are no settings keys.

The change journal (section 7) gains one field for a file edit: `op.afterBackup`, the path of `<data>/changes/aft_<uuid>`, the text
that `write_file` or `edit_file` wrote (the text before is the backup of the undo). The diff view reads both (`diff.md` section 3).

## 17. Workflow files, runs/ and settings.workflows (v0.0.3)

Spec: `workflows.md`.

- `<config>/workflows/<name>.yaml`: a definition (`workflows.md` section 2), read when a workflow is listed or started, so a file
  edited by hand counts at once. The name is the file's. A file with a shipped name, a profile that does not
  exist or any other error is not used and is listed with its reason by `GET /api/workflows`. The agent has no tool that writes here, and the folder is protected like `agents/`
  (a card in every mode: `workflows.md` section 12.1); the owner's page writes it (section 12.2). The shipped definitions are built into the daemon (`workflows/*.yaml` in the source tree).
  A definition may name `checks` (H3, `workflows.md` section 16.2): `[{name, argv, cwd?, timeout (1..3600, default 600), required (default true), env? (names)}]`, 0 to 8;
  a check that runs as root or looks destructive, or names a secret or `KAGENT_` variable, makes the file invalid.
- `<config>/flows/layouts/<name>.json` (a workflow or a flow; they never share a name) and `<config>/flows/layouts/.map.json` (mode 0600, atomic): the places of the boxes on the Flows
  canvas, `{"version": 1, "nodes": {"<node id>": {"x", "y"}}}`, unknown fields refused, at most 200 nodes, x and y within -100000 to 100000
  (`flow-canvas.md` section 10). Only a picture: a file that cannot be read counts as none.
- `<config>/check-approvals.json` (H3, mode 0600, atomic): `{approvals: [{id, project, hash, name, argv, cwd, timeout, env, files: [{path, sha256}], approvedAt}]}`, the
  owner's approvals of exact check commands, keyed by the canonical project folder and the SHA-256 of `{v, argv, cwd, timeout, env (sorted)}` (`workflows.md` section 16.3).
  Written only by the owner's route `POST /api/runs/:id/checks/approve`; revoked by `DELETE /api/checks/approvals/:id`. Protected like `settings.json` (a card in every
  mode for a file tool or a shell line, `hooks/protect.rs`). Never read from a project; a file that cannot be read counts as no approval.
  H9 (`workflows.md` sections 23.4 and 23.5): each approval may carry `sandbox: {mode: "sandboxed" | "unsandboxed", grants?, network?}`, the terms it was given
  under (none: from before H9, valid as unsandboxed), and the file holds `sandbox: [{project, mode, grants: [canonical folders], network: [command hashes], workerNetwork, coderSandbox, setAt}]` (the last two
  default false, `workflows.md` section 29.3),
  the owner's policy per project, written only by `PUT /api/checks/sandbox`. A project with no record is `sandboxed` unless it has approvals from before H9. A
  file that cannot be read counts as no approval and no policy (every project then counts as sandboxed and asks again).
- `<data>/runs/<runId>/`: `run.json` (mode 0600, atomic write, the whole run with a copy of its definition), `plan.json`, `plan.md`,
  `messages/<id>.txt` for a long message to a worker. A file that cannot be read is skipped with a warning and left on disk. A run that
  was planning or working comes back `paused` ("the daemon restarted") when the daemon starts.
- `settings.workflows` (a typed section; protected from the `settings` tool, which decides how much runs unattended): `maxRuns`, 1 to 4,
  default 2, how many runs are `planning`, `awaiting_approval`, `awaiting_checks` or `working` at once (a `parked` run holds no worker and does not count); `continueAfterLimit`, default true: a task parked for a usage limit goes on by itself a minute after the reset (not when the wake is more than 30 minutes late); `backtest: {minFreeGb}`, default 60, 10 to 500: a backtest waits before a replay while the project's filesystem has less free space (workflows.md section 32.5). A value outside the range makes the file invalid;
  an unknown key is refused with the suggestion.
  `push` (A-push, `workflows.md` section 30.3): `{enabled: false, prefix: "kagent/", protected: []}`; `enabled` lets a definition have
  `do: push` and `do: pull_request` (each push and pull request still asks the owner); `prefix` 1 to 40 characters ending in `/`, a valid
  reference name; `protected` at most 20 patterns (`*` within one path component) added to the fixed `main`, `master`, `develop`,
  `release/*`, `trunk`. Unknown keys fail.
  `prReadiness` (OH-6, `pr-readiness.md` section 3): `{enabled: false, maxDays: 7}`; `maxDays` 1 to 30; unknown keys fail.
- `run.json` has `pushes` (A-push, `workflows.md` section 30.8): one entry per task branch of a push step, with the card's facts, its state
  and the sha KAgent last pushed (the lease of the next push). Never a URL's user part. And `pushAddress` `{remote, url, urlHash}`: the push
  address recorded when the run started (section 30.6), the one place it is kept; a URL with credentials never gets this far.
- `push-addresses.json` (data folder): the last pushed address of each project, `{<project folder>: {urlHash, host, path}}`, for the card's
  "first push to this address" and "the address differs from the last push of this project" (`workflows.md` section 30.6).
- Session meta: the session of a run has `origin: "run"` (the workers are its children).
- `<config>/flows/<name>.yaml` (F3a, `flows.md` section 2): a graph flow, read when flows are listed or one is started; a file that is not valid is listed with
  its reason by `GET /api/flows`. Only files directly in the folder count: `layouts/` below it is the canvas's. Protected and backed up as `workflows/` is; no
  tool writes here. A flow and a workflow never share a name.
- `tasks.json`: the schedule of a flow is the task `task_fl_<name>` of kind `workflow` whose `workflow` has `flow: true`. `triggers.json`: a trigger for a flow has `flow` and an
  empty `workflow` (`flows.md` sections 3.2 and 3.3); both fields are absent otherwise.
- `run.json` of a flow run has `flow`, and a run a flow started `parentRun` and `parentNode` (`flows.md` section 2.8); absent in every other run.

## 18. MCP servers, imported conversations (v0.0.3)

Specs: `mcp-client.md`, `import.md`.

- `<config>/mcp.json` (0600, atomic): `{servers: [{name, command, args, env (names), cwd, enabled, tools: {<tool>: {enabled, readOnly,
  accepted (hash), acceptedDescription}}}]}`; unknown keys fail. `<config>/mcp.secret` (0600): `{<server>: {<NAME>: value}}`, a
  credential file (`token-guard.md`). `<data>/mcp-logs/<server>.log`: stderr of a server, 256 KiB at most. Both config files are
  protected files for the file tools and the shell (`hooks/protect.rs`).
- `settings.mcp.enabled` (default true, PROTECTED for the `settings` tool): the master switch.
- `settings.codeGraph` (`mcp-client.md` section 10, PROTECTED for the `settings` tool): `{enabled: false, checkout: "" (absolute; it
  holds `.github/code-graph/server.py` and `requirements.txt`), allowLinks: [] (absolute project folders allowed although a link in them
  leaves the project)}`; unknown keys fail. Switching it on with a checkout that is not valid is refused with the reason.
  `<data>/code-graph.json` (0600, atomic): `{projects: {<folder>: {approvedAt}}}`, the projects the owner allowed to be indexed. The
  index itself is in the project (`<folder>/.code-graph/`, written by the server), excluded through `<folder>/.git/info/exclude`.
- Session meta `imported` (`config.md` section 12 lists the others): `{source: "claude"|"zcode"|"copilot", sourceId, label, stamp, hash,
  importedAt, messages}`. The id of an imported session is `imp-<source>-<24 hex of sha256(sourceId)>`. Stored messages are plain user
  and assistant text (a tool call and its result are text inside an assistant message); the first `messages` of them are the
  import, later ones are the owner's. A new `<id>.jsonl.import` file exists only while an import writes.
- `KAGENT_IMPORT_HOME` replaces the home folder where the sources are looked for (tests and headless suites only).


## 17. settings.routing (v0.0.3)

Spec: `routes.md`. A typed section, PROTECTED for the `settings` tool (it adds places where prompts are sent):

```json
{"routing": {"routes": {"main": {"job": "chat", "entries": [{"model": "gemini::gemini-2.5-flash", "credential": "work"}, {"model": "ollama::qwen2.5:7b"}]}}}}
```

A route name is 1 to 32 characters of `A-Za-z0-9._-`; `job` is `chat` or `vision`; 1 to 8 entries, each `{model, credential?}` with a plain model ref (a route
cannot hold a route) and the name of a credential of that provider; at most 20 routes; the same entry twice is refused; unknown keys and values are refused
(`deny_unknown_fields`). A model setting holds a route as `route::<name>` (`chatModel`, `fallbackModel`, `fastModel`, `visionModel`; not `liveModel`). In a
patch, `null` for a route name removes it. The cool-down of an entry (60 s doubling to 30 minutes) and the record of 500 steps are not settings.

## 19. The task file, recordings and settings.tools (v0.0.3)

- `<data>/sessions/<id>.task.md`: the task file of a conversation (`agent-loop.md` E.1); `SessionMeta.task` (`goal`, `since`, `notes`)
  and `SessionMeta.recordForTests` (default false, left out when false).
- `SessionMeta.contextOff` (`context.md` section 10): `{toolGroups?, mcpServers?, tools?, skills?, memories?}`, what the owner left out of this
  conversation; left out when nothing is. An unknown key of the file is skipped (the route refuses it). Copied by a fork, not by a subagent (which is held to its parent's
  at execution). Only `PUT /api/sessions/:id/context/off` changes it; a run of a scheduled task adds the task's list to
  the task's own session (`automations.md` section 1).
- `<data>/recordings/<session>.jsonl`: the recording of a conversation that switched "Record for tests" on (G.2); removed with it.
- `settings.tools.declare`: `all` or `core` (default `core`); free for the `settings` tool.
## 19. The browser extension (v0.0.3)

- `settings.extension` (`extension.md` section 3): `{enabled: true}`; `false` closes pairing and every capture route (403 `disabled`). A **protected**
  key of the `settings` tool (`settings_tool/keys.rs`).
- `<config>/capture-keys.json` (0600, atomic): `{keys: [{id, name, extensionId, hash, createdAt, lastUsedAt}]}`; `hash` is the SHA-256 of the key,
  hex; the key (`kc_` and 64 hex characters) is never stored. A file that cannot be read is moved to `capture-keys.damaged` and the list starts empty.
- `<data>/capture-items.json` (0600, atomic): `{items: [{id, keyId, action, createdAt, ticket?, conversation?, memory?, clientId?}]}`, the newest 1000:
  what `GET /api/capture/:id` and a retry with the same `clientId` read.
- A memory file may say `source: capture` (`memory.md` section 11): a candidate while `reviewed: false`.
- The extension's own storage (`chrome.storage.local`): `paired` (`{key, extensionId, pairedAt}`), `queue` (up to 50 captures), `defaults`
  (`{action, project, lastProject}`); `chrome.storage.session`: the drafts of the panel.

## 20. tracker.sqlite and settings.tracker (v0.0.3)

- `settings.tracker` (`time-tracker.md`): `{enabled: false, keepDays: 90 (0 to 3650, 0 keeps), sampleSec: 5 (2 to 60), idleMin: 5 (1 to 120), titleMax: 120 (20 to 300), workDays: [1,2,3,4,5], workStart: "08:00", workEnd: "16:30", workFolders: [], includeApps: [], excludeApps: [...], excludeTitles: [...], blockGapMin: 10, minBlockMin: 2, switch: {ask: true, afterMin: 5, everyMin: 15, notificationOnly: true, spoken: false}, breaks: {stretch: {on, min: 50}, eyes: {on, min: 20}, lunch: true, lunchFrom: "12:00", endOfDay: true, spoken: false}, jira: {backend: "auto" (auto, mcp, acli, rest), kind: "cloud" (cloud, server), address: "" (https; http for a loopback address), email: "", mcpServer: "", allowLocal: false, logging: false (the Time view logs to Jira by the owner's click, time-tracker.md section 13), dayCapMin: 960 (60 to 1440)}, worklog: {folder: "" (absolute or ~/), targetMin: 480 (60 to 1440), slotMin: 15 (1 to 60), reviewAt: "16:00" (`HH:MM`, empty: no review notice)}}`. The whole section is a protected key of the `settings` tool: the agent can neither switch logging on nor read it. The Jira credential is not a setting: Secret Service `app=kagent, kind=jira, id=time-tracker`, file fallback `<config>/jira.secret` (0600), the text `<origin>\n<token>` (a credential for another origin is not used).
  `deny_unknown_fields`; a value outside its range makes the settings file invalid. The shipped `excludeApps` are password managers, the shipped `excludeTitles` private
  browser windows, banking and health words (`tracker/settings.rs`; the page shows the same until the owner saves a list). The whole `tracker` section is a
  **protected** key of the `settings` tool, and `get` does not show it: the agent cannot start, widen or read it.
- `<data>/tracker.sqlite` (WAL): `activities(id, start, end, kind, app, title, project, folder, branch, url, client)` with times in unix seconds, `kind` one of
  `work`, `outside`, `excluded` (the last two keep no `app`, no `title` and no detail), `url` and `client` always empty in this item; `decisions(id, at, project,
  evidence, ticket)` (the owner's answers to the switching question: `ticket` empty is not work, `-` is no ticket); `meta(key, value)`: `pausedUntil`,
  `manualUntil`, `currentTicket`, `currentSince`. Raw activities older than `keepDays` and the decisions about them are deleted daily and at the start. The agent's
  file and shell tools refuse the file (and `-wal`, `-shm`): it is on the token guard's list of credential files.

## 21. markets.sqlite, markets.json and settings.markets (v0.0.3)

- `settings.markets` (`markets.md` section 2): `{enabled: false, feeds: {disabled: [], custom: [{id, name, url, kind}]}, thresholds: {crypto: {pct: 7, hours: 1}, stock: {pct: 4, hours: 24}}, rules: [the urgency table],
  channels: {now: {telegram, desktop}, soon, digest}, spokenAlerts: false, quietHours: "23:00-07:00", eveningAt: "18:00", maxNowPerHour: 3, localModel: true, cloudHeadlines: false, fx: {enabled: false, currency: "EUR"}}`. `fx` (`markets.md` section 14.11): holdings totals in one currency with the ECB reference rates, off until switched on, `currency` three capital letters. `deny_unknown_fields` on every
  type; there is no field for an exchange or broker key. `pct` 0.5 to 50, `hours` 1 to 168, `maxNowPerHour` 1 to 20, at most 20 own feeds; an own feed's address passes the egress rules of `web.md`. A `now` rule needs `price: true` or
  severe `types` with `minSources >= 2`; a rule note with a word KAgent does not use (will, should buy, should sell, safe, guaranteed) is refused. The whole `markets` section is a **protected** key of the `settings` tool.
- `<config>/markets.json`: `{schemaVersion: 1, assets: [{ticker, name, aliases, class: "crypto"|"stock"}]}`, at most 200 assets, tickers upper-case and unique.
- `<data>/markets.sqlite` (WAL): `items(key, seen)` (a week), `events(id, ts, urgency, body json)` (a month), `feeds(id, etag, last_modified, last_fetch, last_ok, failures, next_try, error, title, items)`,
  `quotes(asset, ts, price, source, delayed, prev, open)` (48 hours), `daily(asset, day, open, high, low, close, volume)` (for good), `meta(key, value)` (the budget counts of a day, the poll times, the alert state:
  alerts of the hour, folded events, mutes, the day of the last evening and morning summaries), and (F5, `markets.md` section 14) `lots(id, ticker, qty, price, date, note)` and `stops(ticker, price)` with amounts as
  integer counts of 10^-8: the owner's typed holdings, never pruned and never trimmed, in no other file. The database and its `-wal` and `-shm` are `0600`.
- The stock data key: Secret Service `app=kagent, kind=market-data, id=alphavantage`, file fallback `<config>/market-data.secret`.

## 22. Capabilities, artifacts and `imageModel` (v0.0.3, `media.md`)

- `providers.json` schema version 4: a model row may hold `capabilities` (`{input?, output?, tools?, reasoning?}`; kinds `text`, `image`, `audio`,
  `video`) and `rolesPinned: true`; `details` may hold `inputs`, `outputs` and `imagePrice`. Both are left out when empty. A file of version 3
  loads unchanged (every row keeps its roles; `models.md` section 19) and is written as version 4.
- A model row may hold `tags` (`models.md` section 14.0), left out when empty; the version does not change.
- `<data>/sessions/<id>.artifacts/<artifactId>.<ext>` and `<artifactId>.json` (the description: `id`, `kind`, `mime`, `bytes`, `width`, `height`,
  `seconds`, `madeBy`, `prompt`, `at`, `name`), deleted with the session; at most 200 per session.
- `settings.imageModel` (a model ref, empty for none; top level like `visionModel`; protected from the `settings` tool). The tool group `media`
  is a default group (`toolGroups`); `voice.toolGroups` does not hold it by default.
- `settings.videoModel` and `settings.musicModel` (v0.0.3, `media.md` section 9.4): model refs, empty for none, top level like `imageModel`,
  protected from the `settings` tool. A `videoModel` makes `video`; a `musicModel` makes `audio` and is no speech or live model.
- `settings.decisionModel` (v0.0.3, `decision.md` section 5): a model ref, `""` (the default) for none, top level, protected from the `settings`
  tool because it decides where text is sent. It names an enabled model whose `details.kind` is `decision`, never a route; it is emptied when its
  provider is removed, and a model it names cannot be removed (409).
- `<data>/usage.sqlite` gets the table `media_jobs(id, session, kind, provider, model, remote_id, state, spend_id, made_id, micro, currency,
  unpriced, sync, prompt, params, artifact, error, attempts, next_poll_at, created_at, deadline_at, updated_at)` (`media.md` section 9.2): no key.
  At the open, a `submitting` job and a synchronous `running` one become `lost`, and the sweep of held `media_spend` rows skips the hold of a job
  that is `running` or `downloading`. A job's rows go with its conversation. A video artifact is `<artifactId>.mp4` (kind `video`, at most 100 MB);
  `<job>.part` and `<job>.body` in the artifacts folder are a job's download in progress, removed on failure and at the start.
## 20. Agent integration (v0.0.3, `agent-integration.md`)

- `settings.agents` (a **protected** key): `{allow: {read: [group], propose: [group]}}`, the default of what an outside agent's token may call (read-only) and
  propose; empty lists mean the built-in default (read `system, kernel, services, files, hardware`, or `mcpToolGroups`; propose `services, change`). Only the groups
  `system, kernel, services, files, hardware, change` can be listed; the rest is ignored. `deny_unknown_fields`.
- `<config>/agent-tokens.json` (0600, atomic): `{tokens: [{id: "a_<8 hex>", name, hash, createdAt, expiresAt?, lastUsedAt?, allow: {read?, propose?}}]}`; `hash` is the SHA-256 of
  `at_<64 hex>`. At most 10; a damaged file is moved to `.damaged`.
- Audit: kind `agent` (a request to `/api/agent/*`: `{token, tokenId, route, status}`, session `agent:<token id>`); the `toolCall` record of a call of an outside agent has
  `origin: "agent"` and `originDetail: <the token's name>`; the answer to a proposal's card is an `approval` record with `proposalId`, `token` and `via`.
- The change journal: a change made through a token has `sessionId: "agent:<token id>"`; `GET /api/agent/changes` filters by it.
- `settings.agents` also holds the rules of KAgent's own subagents (`agents.md` section 2a, plan T8), protected like `allow` (the
  whole key is protected: the agent can never move its own children to another model or silence the report of a quiet one):
  `workerModel` (a model ref, empty by default: a child then runs on its conversation's model; when set it must be a model the
  providers know, a chat model, not locked and not a live voice model, checked as `PUT /api/settings` arrives) and
  `silentMinutes` (1 to 120, default 10: a running subagent that made no model request and no tool call for that long is reported
  to its parent once).

## 22. The model library (v0.0.3, `local-models.md` sections 8 to 14)

- `settings.models` (typed, `deny_unknown_fields`, a protected key of the `settings` tool): `{"dir": "", "idleMinutes": 10, "routerAtStart": false}`. `dir`
  is absolute or `~/...`, no `..`; empty means `~/models`; layout `<dir>/<author>/<repo>/<file>` (becomes `<dir>/kagent/...` in part 4 of
  `models-folder.md`). It is THE models folder: nothing is loaded or written outside it, the refused values and the four states are
  `models-folder.md` sections 1 and 2 (changed on the Models folder card of Settings -> Models -> Local models: section 9); its pin is `<data>/models/root.json` (0600, `{schemaVersion, path, real, dev, ino, pinnedAt}`). `idleMinutes` (1 to 240) is how
  long a model of the router stays loaded with nothing to do before it sleeps (`--sleep-idle-seconds`, `local-models.md` section 13.4).
  `routerAtStart`: the router starts with the daemon instead of at the first local request.
- `<config>/models/picks.json`: the owner's list, `{"schemaVersion": 1, "picks": [{"repo", "note", "license", "files":
  [{"file", "sizeMb", "label"}], "added"}]}`. Written by the page only; a damaged file reads as an empty list.
- `<config>/hf.secret` (0600, or the keyring `app=kagent, kind=hub, id=huggingface`): the Hugging Face token the owner pastes. Under
  `KAGENT_HOME` the file is used.
- `<data>/models/downloads.json`: the downloads that are not finished (`queued` and `downloading` read as `paused` at start);
  `<file>.part` next to the destination is what was downloaded so far.
- `<data>/models/library.json` (paths added from disk), `registered.json` (file -> Ollama name), `measured.json` (file -> tokens
  per second, memory, day), `modelfiles/` (the Modelfiles written for Ollama), and for the router of `local-models.md` section 13:
  `presets.ini` (0600, rewritten before every start), `router.key` (0600, one line, the router's key: never logged, never on a command
  line, never answered), `router.json` (the router's pid and port while it runs). `<data>/prompt-cache/`: the router's disk prompt cache,
  capped by the sweep (`footprint.promptCacheMaxMb`).
- `<data>/llama/` (0700, `local-models.md` section 13F.1): `builds/<tag>-<backend>/` (KAgent's llama.cpp builds: the active one and at
  most one previous), `staging/` (0700, downloads and the unpacking, emptied after), `installed.json` (0600, `{"active": {"tag",
  "backend", "sha256s", "installedAt"}, "previous": ... | null}`, `deny_unknown_fields`; the folder is built from tag and backend, never
  read from the file), `setup.lock` (while a setup runs). Nothing outside this folder is written by the setup.
- A provider may hold `machine`: `kagent` (the daemon's own router, set by the daemon only; an add or patch that sends it is refused) or
  `own` (the owner's tick "This is my own machine" on a `llama-router` provider). It decides "local" (`chooser.md` section 2).
- `config/model-picks.seed.json` (shipped, read-only, `deny_unknown_fields`): the entries of the owner's first list that were found
  on the Hub on 2026-11-29, offered by a button on an empty list. `config/local-models.json` stays the neutral shipped list.

## 23. settings.ocr, settings.vision and `<data>/ocr/` (v0.0.3, `ocr.md` section 10)

- `ocr.engine`: `auto` (default), `ocria` or `tesseract`; free for the `settings` tool.
- `vision.images`: `picture` (default), `textFirst` or `textOnly`; the `settings` tool may set `textOnly` and may not change it away from it.
- `<data>/ocr/lit/` (the helper), `<data>/ocr/models/ocria-nano/` (the model package), `<data>/ocr/tessdata/` (`eng` and `slv`), `<data>/ocr/tmp/` (an image while it is read, removed after). Sums and sizes are pinned in `ocr/pins.rs`. The model package and the language data move under the models folder (`<models.dir>/kagent/ocr/`, `models-folder.md` section 4) in its part 5.

## 24. Training: training/ and settings.training (v0.0.3, `training.md`)

`<data>/training/`: `datasets.json` (the datasets on disk the owner added, `training.md` section 18.4), `hub-datasets.json` (the datasets downloaded from the Hub: `{schemaVersion: 1, items}`, `datasets.md` section 9), one folder per run `r-<yyyymmdd>-<hhmmss>-<4 hex>/` (`config.json`, `state.json`, `sources.json`, `code.jsonl` (excerpts of the owner's code, section 18.2), `plan.json`, `samples.jsonl`, `attempts.jsonl`, `verdicts.jsonl`, `train.jsonl`, `heldout.jsonl`,
`loss.jsonl`, `eval_rows.jsonl`, `eval.json`, `log.txt`, `train_config.json`, `train_qlora.py`, `pause`, `checkpoints/`, `out/`), the Python environment `env/` (with `ready.json`
when complete), `cache/` (the pip and Hugging Face caches; `HF_HOME` moves to `<models.dir>/kagent/hf-cache` in part 5 of `models-folder.md` and one cargo target folder per validator slot) and `work/` (a private folder per check, removed at its end). Every
file is written to a temporary name and renamed; a line of a `.jsonl` that does not parse is skipped. A trained model is under `models.dir`: `trained/<name>-v<N>/` with the
GGUF, the `adapter/` and `trained.json` (`{name, version, label, teacher, student, run, samples, scores, offered, trainedAt}`). Datasets downloaded from the Hub are under the same folder, as the models folder setting resolves it: `datasets/<author>/<name>/<rev12>-<source>/` with `raw/`, `rows/` and `kagent-dataset.json` (`datasets.md` section 9).

`settings.training` (a protected key: the agent cannot change it; unknown keys are refused): `defaultTeacher` (a model ref, default empty), `windowFrom` and `windowTo` (`HH:MM`,
default `23:00` and `07:00`), `cargo` (a path, empty: discovered), `requireClippy` (default true), `compileSec` (10 to 3600, default 180), `testSec` (2 to 600, default 30), `memoryMb`
(512 to 65536, default 6144), `tasksMax` (16 to 4096, default 256), `python` (default `python3`), `maxFileKb` (4 to 1024, default 64: a larger file of the owner's code is
left out), `allowUnknownLicence` (default false: a dataset without a known licence is refused at Start).

## 25. settings.health.weekly and the built-in task (v0.0.3, `health.md` section 9)

- `settings.health.weekly`: `{enabled: false, day: "sunday", hour: 10, crashesPerWeek: 3, failedUnits: 1, diskFreePercent: 10, journalErrorsPerDay: 200, cleanOwnTemp: true}`. `deny_unknown_fields`;
  ranges: `hour` 0..23, `crashesPerWeek` 1..1000, `failedUnits` 1..1000, `diskFreePercent` 1..90, `journalErrorsPerDay` 1..1000000, `day` a weekday name in English, lower case. The `settings` tool: every key is free except
  `health.weekly.cleanOwnTemp`, which is protected (it lets an unattended run delete KAgent's own temp files).
- `tasks.json` gains an optional `builtin` string on a task (`"weekly_health"`); a task with `builtin` cannot be deleted, and only `enabled` changes on it through the Tasks routes. Its `kind` is `health`.
- The weekly check removes only the two kinds of path of `health.md` section 9.4 (`kagent-*` in a RAM-backed folder, files of `<data>/ocr/tmp/`), each not younger than 24 hours.
- `ArtifactRef.kind` may be `document` (a PDF, `ocr.md` section 12.6); `mime` is `application/pdf`.

## 22. footprint (R5, `footprint.md` section 7.1)

`settings.footprint` (typed section, `deny_unknown_fields`; every key is a PROTECTED key of the `settings` tool: the owner changes them on the screen or in the file, the agent reads them):

| Key | Default | Range | Meaning |
|---|---|---|---|
| `sweepHours` | 24 | 1..168 | hours between growth sweeps (the first 10 minutes after the start) |
| `screenshotDays` | 7 | 0..3650 | days `screenshots/` are kept; 0 = no age limit (the 500 MB total still holds) |
| `imageDays` | 90 | 0..3650 | days the images (64 KB or more) of sessions are kept; 0 = never trimmed |
| `taskOutDays` | 14 | 0..3650 | days the output files of background tasks are kept; 0 = no age limit (the 100 MB total still holds) |
| `logsMaxMb` | 50 | 5..2000 | total size of `logs/` |
| `cacheMaxMb` | 200 | 10..5000 | cache a browser profile of the window may hold |
| `auditRotateMb` | 50 | 1..1000 | size at which `audit.jsonl` is sealed |
| `keepAliveMinutes` | 10 | 0..240 | keep-alive of a conversation's requests to a local Ollama model (0: unload when the answer is done) |
| `unloadIdle` | true | | unload a local model KAgent loaded when nobody used it for its keep-alive |
| `batterySaver` | true | | slow the background work on battery (`footprint.md` section 7.3) |
| `windowKeepWarm` | false | | keep a hidden window's browser alive (before R4 it always was; `footprint.md` section 8.2) |
| `windowCloseAfterSecs` | 0 | 0..3600 | seconds a window stays hidden before its browser is closed (0 = at once) |
| `windowFlags` | true | | the plan's memory flags on the window's browser (`footprint.md` section 8.4) |
| `windowHost` | `browser` | `browser`, `tauri` | which program shows the window; `tauri` is KAgent's own host `kagent-window` when installed (`shell.md` section 10.11) |
## 26. settings.media, the ledger and the prices of media models (v0.0.3, `media.md` section 8)

- `settings.media` (a protected section: the `settings` tool refuses every key under it): `budgets` maps a currency code (three capital letters) to
  `{day?, month?}`, each a decimal text above 0 with at most 6 decimals, e.g. `{"USD": {"day": "2.00", "month": "20"}}`; a `null` removes a currency
  (`{"budgets": {"EUR": null}}`) or a window. `conversation` is the most one conversation may spend in all (media.md section 8.8); `maxPerConversation` (1 to 10000, `null`: none) is how many pictures and sounds one conversation may make. `speechPrices` maps `tts:<providerId>` or `stt:<providerId>` to a price. Unknown keys are refused. Nothing is
  prefilled and the default is no budget.
- A price is `{"unit": "image"|"megapixel"|"second"|"kchars"|"request", "amount": "0.04", "currency": "USD"}` (amount: decimal text, 0 to 1000000, at most 6
  decimals). It is kept on a model row as `capabilities.price` (`providers.json`; image models: per image or per megapixel), in `settings.media.speechPrices`
  (speech), as `mediaPrices` on a provider template (model id to price; only the `gemini` template fills it, with the documented prices of its video and
  music models, `media.md` section 9.7) and as `sttPrice`, `ttsPrice` on a voice catalog entry (no shipped entry fills them).
- `<data>/usage.sqlite` gets the table `media_spend(id, day, month, currency, micro, state, estimated, kind, provider, model, source, session, at)`: money in
  whole micro-units (1/1 000 000 of a unit), `state` `held` or `done`; rows older than 13 months go with the counters; a `held` row left by a crash becomes
  `done`, marked estimated, at the next open.
- A recipe is a skill (`skills.md` section 12): `<config>/skills/<name>/SKILL.md` with a fenced `recipe` block; no new file or setting.


## 27. settings.projectRules (v0.0.3, `routes.md` section 12)

A typed section (`deny_unknown_fields`, `rename_all = "camelCase"`), PROTECTED for the `settings` tool (it decides where a project's content may go):

```json
{"projectRules": {"rules": {"/home/o/work/acme": {"mode": "localOnly"},
  "/home/o/work/beta": {"mode": "allow", "providers": ["ollama", "anthropic#work"], "coders": [{"profile": "claude-edit", "sendsTo": "Anthropic, the work account"}]}}}}
```

The key is a folder, saved canonical (`PUT /api/settings` resolves symlinks and `..`; a folder that does not exist is refused). `mode` is `any` (the default:
no restriction), `localOnly` or `allow`. `providers` (for `allow`, at most 32): a provider id (any of its keys) or `<providerId>#<credential>` (that key only);
an id that names no provider allows nothing. `coders` (at most 16): `{profile, sendsTo}`, `sendsTo` 1 to 200 characters, a profile once. At most 100 rules.
In a patch, `null` for a folder removes its rule. A folder under a rule's folder gets that rule; the deepest rule wins. Rules that cannot be read refuse every
request that carries a project.

## 28. settings.netguard (v0.0.3, `network-guard.md` section 9)

The whole section is a protected key of the `settings` tool: the agent cannot switch blocking on, raise a cap or edit a list. A change with
an unknown key is refused; one in the file switches blocking off (section 2.1). Keys arrive with the stage that reads them.

| Key | Default | Range | Stage |
|---|---|---|---|
| `netguard.blocking.enabled` | false; `mikrotik.containment` when that old key is true and this one is absent | bool: the kill switch of every block, quarantine and lockdown | N1 |
| `netguard.blocking.defaultMinutes` | 60 | 1 to `maxDays * 1440` | N1 |
| `netguard.blocking.maxDays` | 7 | 1 to 30 | N1 |
| `netguard.blocking.maxEntries` | 200 | 1 to 1000 | N1 |
| `netguard.blocking.perMinute` | 5 | 1 to 20 | N1 |
| `netguard.blocking.perHour` | 30 | `perMinute` to 200 | N1 |
| `netguard.enabled` | true | the detection rules | N2 |
| `netguard.detection.miningPorts` | `[3333, 4444, 14433, 14444, 45560]` | 1 to 65535, at most 64 | N2 |
| `netguard.detection.poolDomains` | the curated list of `network-guard.md` section 10 | at most 500 names | N2 |
| `netguard.detection.uploadMiB` | 100 | 10 to 100000 | N2 |
| `netguard.detection.disabled` | `[]` | rule ids | N2 |
| `netguard.retentionDays.names` | 7 | 1 to 30 | N2 |
| `netguard.spoken` | `high` | `off`, `high`, `review`: which network alerts are said in an open live voice session (`network-guard.md` section 13.3) | N5 |
| `netguard.spokenPer10Min` | 3 | 1 to 10: network alerts said in any 10 minutes; more are folded into one "and N more" | N5 |

`watchers.spoken` (section 1, default false) is read since N5: true says the `review` and `high` alerts of the other watchers in an open
live voice session, with the same gate (`network-guard.md` section 13.3).
| `netguard.dns.enabled` | false | bool: the owner may start sessions of the router's sniffer for one device (`network-guard.md` section 23) | N9 |
| `netguard.dns.retentionHours` | 24 | 1 to 168: how long the DNS questions are kept | N9 |
| `netguard.dns.sessionMinutes` | 10 | 1 to 10: the longest session (the owner decided on 10-minute sessions) | N9 |

The marker of a running sniffer session is `<data>/netguard-sniffer.json` (0600, `{device, pc, started, until, saved}`: `saved` is the owner's own sniffer settings, written back at the end; section 23.3 of
`network-guard.md`); it is removed when the stop succeeded.

## 29. settings.spend (v0.0.3, `spend.md` section 5)

A typed section (`deny_unknown_fields`, `rename_all = "camelCase"`), PROTECTED for the `settings` tool: the agent can never raise the caps
of what model requests spend, their ask line or their currency.

```json
{"spend": {"currency": "USD", "askPerRequest": "0.20", "perConversationPerDay": "2.00", "perDay": "5.00"}}
```

Amounts are decimal text above 0 with at most 6 decimals, in `currency` (three capital letters); a key left out has the default shown; an
unknown key, `null`, 0 or a malformed amount is refused. `askPerRequest`: a request whose estimated input cost is over it asks (or, unattended,
stops); `perConversationPerDay`: what one conversation (its subagents included) may spend in a local day; `perDay`: what all model requests may
spend in a local day. A model priced in another currency is not converted (the guard cannot see it).


## 30. projects.json (v0.0.3, `sidebar.md` section 12)

`<config>/projects.json` (0600, written atomically): the projects the owner added. A typed file (`rename_all = "camelCase"`,
`deny_unknown_fields`); an unknown key makes the whole file unreadable, and an unreadable file is never overwritten.

```json
{"projects": [{"path": "/home/me/code/kagent", "name": "KAgent", "addedAt": "2026-12-06T09:00:00Z", "hidden": false, "coderProfile": "", "note": ""}]}
```

- `path`: the canonical folder; unique. `name`: 1 to 60 characters, no control characters, unique ignoring case (it is what `coder_run`,
  `tickets` and the voice interview say). `addedAt`: UTC, RFC 3339. `hidden`, `coderProfile` (empty: the global default profile) and `note`
  are kept for the side menu, the Settings page and the coder: Settings -> Projects edits `name`, `coderProfile`, `note` and `hidden` through
  `PATCH /api/projects/{name}` (`ui-settings.md` section 24); the coder reads `coderProfile` in a later part.
- PROTECTED like `providers.json`: only the owner's routes (`api.md`, `/api/projects`) write it. The `settings` tool has no key for it (it is
  not in `settings.json`), the file tools and the shell refuse to write it (`protect.rs`, the `files` list) and the file tools refuse to read
  it (the `credentials` list), in every mode.
- Absent file = the first start with this build: the daemon then adds every folder that already has a session or tickets (and still exists)
  and writes the file, so nothing leaves the owner's view. With the file present nothing is added by itself: a project the owner removed
  stays removed although its sessions remain.
- Removing a project deletes its entry only. Sessions (`SessionMeta.project`), tickets (`tickets/<id>.json`) and memories keep their folder
  path and still resolve by it.

## 31. settings.desk and `<data>/desk/` (v0.0.3, `factory.md` section 5)

```json
"desk": {"autoPlan": true, "plansPerDay": 10, "build": "single", "teamWorkflow": "team-ticket",
         "planModel": "fable", "buildModel": "auto", "securityBuildModel": "opus", "auto": {}}
```

| Key | Rule |
|---|---|
| `desk.autoPlan` | boolean, default true: a ready ticket of kind `project` or `self` is planned by Claude Code at once; off: it waits for the Plan button |
| `desk.plansPerDay` | 1..100, default 10: plan runs the desk starts in one local day |
| `desk.build` | `single` (default) or `team`: what Go starts when the owner does not pick (`factory.md` section 7.1); a go by voice always follows it |
| `desk.teamWorkflow` | a workflow name, default `team-ticket`: the workflow of a team build; it must have a `team` (`workflows.md` section 26) |
| `desk.planModel`, `desk.buildModel`, `desk.securityBuildModel` | a coder's model name (`coders.md` section 3.2: `^[A-Za-z0-9][A-Za-z0-9._:/@+-]{0,99}$`) or empty (no `--model`); `buildModel` may be `auto` (the plan's recommendation); defaults `fable`, `auto`, `opus` (`factory.md` section 5.2) |
| `desk.auto` | `{"<absolute folder>": {"on": bool}}`, at most 100, default `{}` (off everywhere): in a project that is on, the owner's own move of a ready ticket to `todo` starts its plan (`factory.md` section 12); when two spellings of one folder disagree, off wins |

The section is typed (`deny_unknown_fields`) and PROTECTED: `desk` is in `PROTECTED_KEYS` of the `settings` tool. Files:
`<data>/desk/<key>.json` (the desk's state of a ticket, 0600, atomic), `<data>/desk/<key>/plan-<round>.md` (the plans, 0600) and
`<data>/desk/count.json` (`{day, count}`: the plan runs of the local day, kept over restarts), `<data>/desk/queue.json` (`{paused, why, items, goes, seq, seal}`, and `queue.seen` `{seq, seal}` beside it: the tickets that wait
for their plan and the Gos that wait for a free run, sealed with `<config>/runs.secret`; one that does not verify, or is older than `queue.seen`, becomes `queue.json.refused`: `factory.md` 12.4)
and `<data>/desk/limit.json` (the last Claude Code limit seen: `{until, said}`, shared with the self queue). `<data>/outcomes.json` (`factory.md`
section 6): the last 200 outcomes (`{id, key, event, sentences, told, toasted, ...}`, 0600, atomic), so an outcome is made and told once
over restarts.

## 31b. settings.issues and `<data>/ticket-signals.json` (v0.0.3, `tickets.md` section 15)

```json
"issues": {"onChange": "propose", "projects": {"/home/me/code/app": "do"}}
```

| Key | Rule |
|---|---|
| `issues.onChange` | `off`, `propose` (default) or `do`: what an owner's edit of a ticket's description or doneWhen may lead to; `do` starts only the desk's plan, never a build |
| `issues.projects` | `{folder: mode}`, at most 100, absolute folders; an entry wins over `onChange` for that project; `/a/`, `/a//`, `/b/../a` and a link are the folder `/a`, and the stricter mode of two spellings holds |

Typed (`deny_unknown_fields`) and PROTECTED: `issues` is in `PROTECTED_KEYS`, so the agent cannot turn `do` on. `<data>/ticket-signals.json`
(0600, atomic): `{said: [id], refused: [id], starts: [time]}`, each list bounded (500, 500, the starts of the last hour): what the
window was told once, which proposals the owner refused, and the plans `do` started in the last hour (the cap of 3). A file that cannot be read is never replaced by an empty one: the page says so, nothing new is announced and `do` starts nothing, until the owner sets it aside from the page (it becomes `ticket-signals.json.damaged-<time>`, kept).

## 31c. settings.tickets.jiraMirror (v0.0.3, `tickets.md` section 16)

```json
"tickets": {"jiraMirror": {"enabled": false, "project": "KA", "issueType": "Task"}}
```

| Key | Rule |
|---|---|
| `tickets.jiraMirror.enabled` | boolean, default false: the ticket pane offers Mirror to Jira and its routes accept it; off: 403 `mirror_off` |
| `tickets.jiraMirror.project` | a Jira project key `[A-Z][A-Z0-9]{1,9}`, required while enabled |
| `tickets.jiraMirror.issueType` | 1..60 characters, no control character, default `Task` |

Typed (`deny_unknown_fields`) and PROTECTED (`tickets.jiraMirror` is in `PROTECTED_KEYS`): the agent can neither switch the mirror on nor
change its project. The Jira address and credential are `tracker.jira` (section of the time tracker). The ticket's record of its issue is
its field `jira` in `<data>/tickets/<id>.json` (`tickets.md` 16.2).

## 32. settings.review and `<data>/review/` (v0.0.3, `factory.md` section 9)

```json
"review": {"enabled": true, "sessionsPerDay": 10}
```

| Key | Rule |
|---|---|
| `review.enabled` | boolean, default true: the session review may be started (by the owner's button or word); off: every start is refused |
| `review.sessionsPerDay` | 1..100, default 10: sessions sent to Claude Code in one local day (a clean session costs no run and is not counted) |

The section is typed (`deny_unknown_fields`) and PROTECTED: `review` is in `PROTECTED_KEYS` of the `settings` tool. Files (0600, atomic):
`<data>/review/findings.json` (the last 500 findings with their state), `<data>/review/reviewed.json` (the sessions reviewed, by id, with
the time), `<data>/review/count.json` (`{day, count}`, kept over restarts) and `<data>/review/last.json` (the report of the last review).

## 33. settings.selfQueue and `<data>/self/` (v0.0.3, `factory.md` section 10)

```json
"selfQueue": {"enabled": false, "day": "saturday", "at": "08:00", "plansPerWeekend": 10, "buildsPerDay": 3}
```

| Key | Rule |
|---|---|
| `selfQueue.enabled` | boolean, default **false**: the weekend schedule runs (it spends the owner's Claude Code subscription while he is away); off: never |
| `selfQueue.day` | `saturday` (default) or `sunday` |
| `selfQueue.at` | `HH:MM`, default `08:00`, local time |
| `selfQueue.plansPerWeekend` | 1..10, default 10: self tickets one run plans |
| `selfQueue.buildsPerDay` | 1..10, default 3: self builds started in one local day (one at a time always) |

The section is typed (`deny_unknown_fields`) and PROTECTED: `selfQueue` is in `PROTECTED_KEYS` of the `settings` tool. Files (0600, atomic):
`<data>/self/state.json` (`lastWeekend`, `lastResult`), `<data>/self/builds.json` (`{day, count}`), `<data>/self/checked.json` (the build runs checked after their end) and
`<data>/self/guard/<key>.json` (the owner's refs and checkout when the self build of `<key>` started).

## 34. settings.home (v0.0.3, `home-assistant.md` section 2)

```json
{"enabled": false, "url": "", "maxEntities": 20, "sensitive": [], "unattended": [], "maxActsPerTurn": 10}
```

| Key | Rule |
|---|---|
| `home.enabled` | boolean, default **false**; refused while `url` is empty; off, the tool `home` is neither offered nor run |
| `home.url` | the origin of the owner's Home Assistant, `http(s)://host[:port]`, no path, query, fragment or user; plain `http` only for a loopback, private or local name (`web::guard::check_host`) |
| `home.maxEntities` | 1..100, default 20: entities in one action |
| `home.sensitive` | entity ids (at most 200) the owner marks: treated like a lock (`home-assistant.md` section 6.4) |
| `home.unattended` | entity ids (at most 200), default empty: an ordinary action on them may run from a task, a workflow, a subagent or an outside agent (section 6.5); never a lock, alarm panel, valve, siren, scene, script or a marked device |
| `home.maxActsPerTurn` | 1..100, default 10: `act` calls between two messages of the owner in one conversation (section 6.6) |

Typed (`deny_unknown_fields`) and PROTECTED (`home` is in `PROTECTED_KEYS` of the `settings` tool). The token is not here: it is the secret slot
`home-assistant` / `token` (the keyring, or `<config>/home-assistant.secret` 0600 under a test's `KAGENT_HOME`), kept as `<origin>\n<token>` and sent
only to that origin; the file is in the token guard's credentials list.

## 35. settings.remote and its files (v0.0.4, `remote.md` sections 3, 5, 6 and 7)

```json
{"mode": "off", "address": "", "port": 7443, "advertise": "", "pairingAddress": "", "pairingPort": 7444, "publicAcknowledgement": "",
 "certFile": "", "keyFile": "", "push": {"enabled": false, "projectId": "", "applicationId": "", "apiKey": "", "senderId": "", "longTurnSec": 60}}
```

Typed (`deny_unknown_fields`) and PROTECTED: `remote` is in `PROTECTED_KEYS` of the `settings` tool. Stricter than the other protected sections: `PUT /api/settings` refuses the
key for everybody; only `PUT /api/remote/settings` from the owner's window writes it, never a Remote session. The rule of each key: `remote.md` section 3.1. Limits are constants, not keys.

| File | What |
|---|---|
| `<config>/gateway/` (0700) | the Gateway's own: `tls.key`, `tls.crt`, `device-ca.key`, `device-ca.crt`, `gateway-key.secret` (each 0600) |
| `<config>/gateway-key.json` (0600) | `{hash, issuedAt}`: the SHA-256 of the Gateway key |
| `<config>/remote-devices.json` (0600) | `{schemaVersion, machine, devices: [{id, name, tlsKey, stepUpKey, pairedAt, lastSeen, failures, failedAt?, push?}], revoked: [{id, name, at, cause}]}` |
| the Firebase credential | Secret Service (`app=kagent, kind=remote-push, id=fcm`), file fallback `<config>/remote-push.secret` (0600) |
| `~/.config/systemd/user/kagent-gateway.service` | the Gateway's unit, disabled until the owner turns a mode on |

All of them are written atomically and never through a link. The first four rows are on the token guard's credential list, the unit is a protected file. A damaged file is moved to `.damaged` and
means no key, or nobody paired. The pairing code, Step-up challenges and attention items are in memory only.

## 36. triggers.json and `<data>/triggers/` (v0.0.3, `triggers.md`)

- `<config>/triggers.json` (0600, atomic): `{triggers: [Trigger]}`, at most 50, typed (`deny_unknown_fields`); the shape is `triggers.md` section 2. Written only by the owner's
  routes. A file that cannot be read fires nothing and is not overwritten.
- `<data>/triggers/receipts/<trigger>/<sha256 of the key>.json` (0600): `{key, payloadHash, at, state: "claimed" | "started" | "refused", event, depth, run?, reason?, mac}`, made with exclusive
  create before a run starts, kept 90 days.
- `<data>/triggers/decisions/<trigger>.jsonl` (0600): the last 200 events that started no run, those of strangers counted in one line per reason.
- `<data>/triggers/state/<trigger>.json` (0600): what the poll has seen (with each repository's id), when it is read next and why the last reading failed, the one kept event (signed), the mismatch that is shown.
- `<data>/triggers/calls.json` (0600): the times of the `gh` calls of the last hour.
- A trigger, a receipt and a kept event carry `mac`, an HMAC-SHA256 with `<config>/runs.secret`; one without a right one starts nothing (`triggers.md` section 2, rule 8).

The file and the folder are on the protect list like `settings.json` (`hooks.md` section 5).

## 37. `settings.kube` (v0.0.3, `kubernetes.md` section 3)

`{"enabled": false, "kubectl": "", "clusters": [{"name", "kubeconfig", "context", "production"}], "defaultCluster": "", "requestTimeoutSec": 15, "logs": {"maxLines": 200, "maxBytes": 65536}}`.
Off by default. A protected key: only the owner's token changes it, never the `settings` tool. Each cluster is a kubeconfig file (empty: `~/.kube/config`) and one
context of it; nothing under `/etc/rancher` is accepted. It holds no credential. The listed files are on the token guard's credential list.

## 38. `settings.seccheck` and `<data>/seccheck/` (`security-checks.md` sections 4, 5 and 9)

`{"enabled": false, "cloudReports": false, "targets": [{"id", "kind": "repo"|"site"|"server", "value", "label", "addedAt"}], "signs": {"servers": [{"target": "<target id>", "behindProxy": false}], "trusted": ["<address or network>"], "thisPc": false, "trustedPrograms": ["<process name>"]}}`. Off by default, at most
50 targets, unknown keys refused; a section that cannot be read counts as off. A protected key: only the owner changes it, in the window or on a paired phone with a Step-up (`security-checks.md` section 22), never the agent's file
tools, the `settings` tool, a task, a hook or an outside agent. `PUT /api/settings` changes `enabled` and `cloudReports` only; `targets`
are written by the routes of `api.md` section 36. A target of kind `repo` may hold `"cloudCode": true` (absent: false): a deep audit may send this
repository's code to a cloud model (`security-checks.md` section 21); it has a route of its own too.
`signs` (attack signs, `security-checks.md` section 19; empty by default, left out of the file while empty) is changed by `PUT /api/settings`:
at most 20 servers, each a target id once, and at most 50 trusted entries, each an IPv4 or IPv6 address or a network (`203.0.113.0/24`), a network at least /8 (IPv4) or /16 (IPv6);
unknown keys and an entry that does not parse fail the save. Where a server's logs were read up to is in `seccheck.sqlite`.
The owner's saves are sealed (a SHA-256 of the section in `seccheck.sqlite`); a section with another hash counts as off until it is confirmed
(`security-checks.md` section 4). `PUT /api/settings` also takes `seccheck.revision`, the revision the sender saw: it is compared and never stored.

- `<data>/seccheck/seccheck.sqlite` (0600): proof states and site tokens, runs (kept 180 days), checks of a run, findings, assets, evidence rows,
  the claim and the place of a review finding (section 21), retests (at most 50 a finding) and per finding the key of its ticket (`security-checks.md` section 20), and the decoy paths of a watched server
  (the owner's secret, section 19.8).
- `<data>/seccheck/evidence/<first 2 hex>/<sha256>` (0600): at most 64 KiB a file and 200 MB in all; removed only for findings `fixed` for 90 days, or
  with their target by the owner.

No file tool reads or writes the folder and a shell command that names it is refused.

## 39. `settings.research` and `<data>/deep-research/` (v0.0.4, `research.md`)

`{"depth": "normal", "unattendedCost": "0"}`. `depth` (`quick`, `normal`, `thorough`): of a research that names none. `unattendedCost`: the most one unattended research
may cost, in `spend.currency`; `"0"`: unattended work starts none. A protected key: the agent cannot change it.
The jobs are `<data>/deep-research/<session>/<id>.json` (0600), deleted with their conversation. The folder is on the protected list of the file tools.
