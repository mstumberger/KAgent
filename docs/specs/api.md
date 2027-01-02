# Spec: daemon API (HTTP + WebSocket)

Base: `http://127.0.0.1:7878`. All JSON is camelCase. Types referenced here are defined
in `config.md` (settings, providers) and `crates/kagent-core/src/protocol.rs`
(Message, AgentEvent).

## 1. Transport and auth

- Bind `127.0.0.1:7878` only. Reject any request whose `Host` header is not
  `127.0.0.1:7878` or `localhost:7878` with 421.
- Every `/api/*` request needs `Authorization: Bearer <token>`. The two WebSockets open with a one-time ticket
  (`/ws?ticket=`, `/live?ticket=`) asked for with that header at `POST /api/socket-ticket`, and check the `Origin`
  (`token-guard.md` section 4.2); the token is in no address. Missing/wrong -> 401. Compare in constant time. The one exception is
  the four routes of the browser extension (section 16): they take a capture key, not this token, and the token is not
  accepted there.
- Remote access (v0.0.4, off by default; `remote.md`, section 34): the daemon still binds loopback only. Its Gateway sends `Authorization: Bearer
  gk_...` (the Gateway key) with `X-KAgent-Device`: such a request has a **remote origin**, a Paired device. Every route has one class for it: passes,
  needs a Step-up (403 `step_up_required`), or is done at the machine only (403 `machine_only`) (`remote.md` sections 6.4 and 9.2). A request with the
  Gateway key and an `Origin` is 403; a socket ticket it asked for opens a socket for that device only.
- No CORS headers (same-origin only), except on those four routes, for the paired extension's origin only; no
  wildcard anywhere. The web app is served from `/` (static
  `web/dist`, SPA fallback to `index.html`) without auth; it gets the token once for a window ticket
  (`shell.md` section 10.4) and keeps it in localStorage.
  Every path that is not a file of `web/dist` (`/settings/models`, `/tickets/KA-1`,
  `/chat/<id>`: the addresses of the router, `shell.md` section 2) answers **200** with
  `index.html` and `Cache-Control: no-cache` (it was 404 with the page before v0.0.3). A path
  under `/api/` that matches no route answers 404 `{"error": {"code": "not_found", ...}}`
  (401 first when the token is missing), never the page.
- Errors: HTTP status + `{"error": {"code": "not_found|invalid_input|conflict|unauthorized|provider_error|internal", "message": "..."}}`.
- Request body limit 2 MiB.

## 2. Shared types

```ts
type SessionMeta = { id: string; title: string; createdAt: string; updatedAt: string; messageCount: number; running: boolean };
type ProviderView = { id: string; name: string; templateId: string; enabled: boolean;
  api: { type: ApiType; baseUrl: string; headers: Record<string,string> };
  apiKeyMasked: string; hasKey: boolean; models: ModelView[]; modelsFetchedAt: string; lastError: string };
type ModelView = { id: string; name: string; enabled: boolean; ref: string; // "<providerId>::<modelId>"
  config: ResolvedModelConfig };   // config.md ModelConfig, fully resolved
type Template = { id: string; name: string; api: {type: ApiType; baseUrl: string}; keyUrl: string; models: string[]; liveModels: string[]; voices: string[] };
type ToolView = ToolContract & { group: string; enabled: boolean };  // tool.rs ToolContract
type Change = /* config.md section 7 */;
type Alert = /* alerts.md section 1 */;
type AuditRecord = /* config.md section 6 */;
```

## 3. Endpoints

| Method path | Request | Response |
|---|---|---|
| GET `/api/state` | | `{version, buildCommit /*12 characters of the commit the daemon was built from, or "unknown"*/, buildTree /*"clean", "dirty" or "unknown"*/, settings, pendingApprovals: ApprovalRequest[], running: string[] /*session ids*/, chatModelValid: boolean, privHelper: "installed"\|"missing", daemonPath: string /*the full path of the running daemon: `kagentd` is on no PATH after an install, so the root helper hint of Settings -> General shows this path, quoted for the shell*/, alertsOpen: number, voice: {thinkMedianMs: number\|null}}` (`voice.thinkMedianMs`: the median of the last 5 brain turns of a voice session, in ms, kept in memory; `null` until one ran; Settings -> Voice warns over 4000) |
| PUT `/api/settings` | partial settings | full settings. Changing `permissionMode`/`rules` applies immediately to the engine |
| GET `/api/providers/templates` | | `Template[]` |
| GET `/api/providers` | | `ProviderView[]` in `order` |
| POST `/api/providers` | `{templateId, name?, baseUrl?, apiKey?, headers?}` | `ProviderView` (201). Prefills models from the template; a provider whose models come from its own list (`opencode`, `opencode-go`, `openrouter`) is fetched at once, a failure left on the card |
| PUT `/api/providers/:id` | `{name?, baseUrl?, apiKey? /*"" = keep, null = clear*/, headers?, enabled?, models?: [{id, enabled, config?}]}` | `ProviderView` |
| DELETE `/api/providers/:id` | | 204; every model setting naming one of its models (`chatModel`, `fastModel`, `fallbackModel`, `visionModel`, `liveModel`) is set to "" |
| POST `/api/providers/:id/fetch-models` | | `ProviderView` (merged into the entry as it is when the answer arrives; new models arrive disabled, models.md section 3; an entry whose `architecture.output_modalities` holds `"decisions"` becomes a decision model, `details.kind: "decision"`, `decision.md` section 2) or 502 `provider_error` |
| POST `/api/providers/:id/test` | `{modelId?}` | `{ok, latencyMs, reply?, unlocked?, error?: {code, message}}` (one short completion "Reply with OK"; a decision model is asked one fixed yes-or-no question instead and `reply` is like `yes, 0.98`, `decision.md` section 3; `code` is one of `auth`, `model_not_found`, `rate_limit`, `network`, `server`, `no_endpoint`, `provider_unavailable`, `model_unavailable`, `unknown`: `models.md` section 17; the string `error` of before is gone). On a free model of OpenCode (`details.gated`) a 200 answers `unlocked: true` and is remembered for the model (`details.freeAnswered`); a 403 answers `ok: false`, code `model_unavailable` and the text "free only inside OpenCode: ..." and is remembered as `false`, also for a model a test had unlocked before (`models.md` section 15) |
| PUT `/api/providers/order` | `{order: string[]}` | 204 |
| GET `/api/models` | | `{chat: ModelView[], fast: ModelView[], live: ModelView[], vision: ModelView[], embedding: [{ref, id, name, providerId, providerName, local}]}` (enabled only) |
| GET `/api/tools` | | `ToolView[]` |
| GET/POST `/api/agent-tokens`, PUT/DELETE `/api/agent-tokens/:id` | `{name, expiresInDays?, allow?}`; `{allow}` | v0.0.3 (`agent-integration.md` section 2): Settings -> Agents. GET: `{tokens, defaults, configured, eligible, recent, proposals, limits}`; POST: 201 with the token ONCE; DELETE: 204, the token is refused at once and its proposals are cancelled. The owner's token only |
| POST `/api/ui/tools/:name/call` | `{input}` (v0.0.3) | the same answer: a tool the owner's window runs itself (Security report, "Open" of a skill file). Session `ui`, origin `chat`, no group filter |
| GET `/api/sessions` | | `SessionMeta[]` newest first |
| POST `/api/sessions` | `{title?, model?, reasoningLevel?}` (the last two from S41, section 8) | `SessionMeta` (201) |
| GET `/api/sessions/:id` | | `{meta: SessionMeta, messages: Message[]}` |
| DELETE `/api/sessions/:id` | | 204, and its subagents' sessions and its images folder go with it; 404 for an unknown session; 409 `conflict` ("the conversation is running: stop it first") while it or one of its subagents has a turn running (v0.0.3, `shell.md` section 5; it cancelled the turn before) |
| POST `/api/sessions/:id/messages` | `{text, via?: "text"\|"voice", images?: [imageId], documents?: [artifactId]}` | `{status: "started", turnId}` or `{status: "queued"}`; 409 for the session of a subagent (read-only); `text` may be empty when `images` or `documents` is not (S46; `ocr.md` section 12.8: a PDF artifact's first 10 pages are read into the message; 400 over 3 documents or for an artifact that is not a PDF, 404 for an unknown one); 400 over 4 images, 404 for an image the session does not have; 409 `refused` (with a notice) when nobody can read the images (`vision.md` section 2) |
| POST `/api/sessions/:id/diagrams/:diagramId/edit` | `{diagram}` (`diagrams.md` section 13.6) | the owner's edited flow of an answer: `:diagramId` is `<session>.<n>`; the daemon loads the stored original, computes the difference and posts the message itself; answers as posting a message (`queued` while a turn runs); 409 `refused`, before anything is stored, when no turn can start (no chat model selected, every model of the route out); 400 for another field, a refused or unchanged diagram or an original that is not a flow, 404 when the conversation did not make that diagram, 409 for the session of a subagent |
| POST `/api/sessions/:id/images` | multipart, the file in the field `file` | `ImageRef` `{id, mime: "image/png"\|"image/jpeg", width, height, bytes}` (S46, `vision.md` section 1): re-encoded, longest side 1568, EXIF dropped; 413 over 8 MB, 415 for a type that is not PNG, JPEG or WebP, 400 for a file that does not decode, 404 unknown session |
| GET `/api/sessions/:id/images/:imageId` | | the stored image (`Cache-Control: private`, bearer token); 404 |
| POST `/api/sessions/:id/cancel` | | `{cancelled: boolean}` |
| POST `/api/stop-all` | | `{cancelledTurns: number, killedProcesses: number, queue: string \| null}` (`queue`: the pause of the desk's queue could not be written and why, `factory.md` 12.6) |
| POST `/api/approvals/:requestId` | `{decision: "allowOnce"\|"allowSession"\|"allowAlways"\|"deny"\|"answer", reason?, answer?}` | 204, or 404 if already resolved. `answer` (tools.md section 19b) answers a question card: `answer` is `{"<question>": "<label>" \| ["<label>", ...]}` |
| GET `/api/system` | | `system_info` JSON |
| GET `/api/voice/levels?since=<seq>` | | `{seq, state: "speaking"\|"listening"\|"thinking"\|"tool"\|"approval"\|"idle", detail, bands: 16, frames: [{seq, tMs, who: "user"\|"assistant", rms, bands: number[16]}]}` (max 96 frames, newest; 0..1 loudness envelope) |
| GET `/api/doctor` | | `{score, checks: [{name, status: ok\|warn\|bad, detail, penalty}], at}` |
| GET `/api/sentinel` | | `{honeytokens: [{path, kind, marker}], baseline: bool}` |
| GET `/api/net` | | `{configured, config: RouterConfig, router: {ok, resource?, connections?, interfaces?, error?}}` |
| PUT `/api/net/router` | `{host, user, password?, flowPort, honeypotIp, trapUser, https, fingerprint?}` | same as GET; pins the TLS fingerprint on first contact, persists `settings.mikrotik`, restarts collectors |
| GET `/api/net/devices` / `/api/net/top?device=&minutes=` | | device rows / top flows |
| POST `/api/net/unblock` | `{address, alsoUnknown?}` | `{removed, leftUnknown}`; through the network guard's `actions::unblock`, journaled and audited (`network-guard.md` section 5); the owner's route |
| POST `/api/voice/demo` | | 202; plays ~6 s of synthetic speech levels (test visualizers without voice) |
| POST `/api/voice/listen-start` | `{marker}` | `{start: bool}`: `true` once, for the marker the daemon made when it opened the window at login (valid 2 minutes); `false` for a wrong, used or old one (`voice.md` section 14.3) |
| POST `/api/voice/listen-marker` | none | `{marker}`: a marker for the owner's own click (the tray's Listen with no window, `scripts/kagent-overlay.sh --talk`); the caller opens the window with `listen=<marker>`; same rules as above, but the session it starts is not "started at login" (`voice.md` section 14.3) |
| POST `/api/ui/ticket` | none | `{ticket, expiresInSecs: 30}`: a one-time ticket for a launcher that opens a window with `#ticket=<id>` (`shell.md` section 10.4) |
| POST `/api/ticket/redeem` | `{ticket}` | `{token}` once. No bearer (the ticket is the credential): loopback peer only, no `Origin` or the daemon's own, the Host check still applies. 401 `ticket_refused` for a used, expired or unknown ticket; 403 for another peer or origin (`shell.md` section 10.4) |
| POST `/api/ui/window` | `{mode: compact\|full\|hidden}` or `{maximize: true\|false\|"toggle"}` or `{minimize: true}` | `{ok}`: the daemon's window into that mode (started when needed). With `maximize`: `{ok, maximized}`, the main window maximized or restored by the window manager; only in full mode, else `{ok: false, error}` (`shell.md` section 10.9). With `minimize`: the main window minimized, it stays in the taskbar; the same refusal |
| POST `/api/ui/frame` | `{drag: "move"\|"resize:<edge>"\|"stop"}` | `{ok}`: an in-process drag of the widget or the frameless main window (`shell.md` sections 10.3, 10.9). `{ok: false, error}` in hidden mode and for a maximized main window |
| POST `/api/ui/ready` | none | `{ok}`: the page's first paint or a layout switch is done; the daemon shows its window (opacity 1) if it held it. Changes nothing else (`shell.md` section 10.8) |
| GET `/api/voice/providers` | | `{providers: [catalog entry + hasKey], stt: {provider, model, url, missing}, tts: {provider, model, voice, url, missing}, engine, usage, elevenlabs: {region, regions: [{id, host}]}}` (`voice-providers.md` section 6); a key is never in it |
| PUT `/api/voice/providers/:id/key` | `{key}` | `{id, hasKey: true}`; 404 outside the catalog; 400 for a key that is not one printable token |
| DELETE `/api/voice/providers/:id/key` | | `{id, hasKey: false}` |
| POST `/api/voice/test/stt` | `{audio: base64 PCM16 mono, rate?: 16000}` | `{text, language, seconds, lowConfidence, tookMs, provider, model}`; one request to the provider, on the owner's click; at most 15 s; 400 when nothing is set, 502 with the provider's plain sentence |
| POST `/api/voice/test/tts` | | `{audio: base64 PCM16, rate, sentence, tookMs, provider, model, voice}`; one request |
| GET `/api/audit?limit=100&before=seq` | | `AuditRecord[]` |
| GET `/api/audit/verify` | | `{ok: true, count}` or `{ok: false, brokenAt: seq, reason}` |
| GET `/api/changes?limit=50` | | `Change[]` |
| POST `/api/changes/:id/undo` | | `Change` (status updated); goes through approval like a tool call (undo_change) |
| POST `/api/changes/:id/comments` | `{comments: [{path, line, side: "new" \| "old", text}]}` (the limits of `diff.md` section 9; owner only, no agent route) | `202 {via: "conversation" \| "steering", state, comments}`: one note with the owner's words by file and line, sent as his message to the conversation that made the change (a turn starts, or `queued` behind the running one); a running subagent is told by steering; 400 for a bad comment, 404 for an unknown change or a conversation that is gone, 409 for an ended subagent (`diff.md` section 10) |
| GET `/api/alerts?status=open` | | `Alert[]`, each with `asks: boolean`: acknowledging it always asks (`alerts.md` section 1.1, rule 2) |
| POST `/api/alerts/:id/ack` | `{note?, severity?, count?}`; `severity` and `count` (both or neither, else 400) are the alert as it was shown | `Alert` with `ackedBy: {by, sessionId?, at}`; writes an audit record (`alerts.md` section 1.1); 404 for an unknown id; 409 `changed` when it is not what was shown any more (rule 5 there); 500 when the record cannot be written; nothing is changed then |
| POST `/api/alerts/:id/investigate` | | `{sessionId}`: new session seeded with the alert evidence, turn started |
| POST `/api/sentinel/honeytokens` | `{enable: boolean}` | `{tokens: [{path, kind}]}` |
| POST `/api/sentinel/rebaseline` | | `{takenAt, items: number}` |
| GET `/api/net/devices` | | devices rows (config.md 10) |
| GET `/api/net/top?device=&minutes=60` | | `[{dst, dport, proto, bytes}]` |

Note: `allowSession` is an addition to the drafted `ApprovalDecision` enum in
`permission.rs` (S4 adds it): allowed for the rest of this daemon run, in this session
only (per tool + rule_key, kept in memory only). A call made from another session, or
with no session id, never matches it.

## 4. WebSocket `/ws?ticket=<ticket>`

The ticket: `POST /api/socket-ticket {"socket": "events"}` (owner's bearer) -> `{ticket, expiresInSecs: 30}`, one use,
for this socket only. No `Origin` or the daemon's own, else 403; a missing, used, expired, guessed or other socket's ticket
-> 401 before the upgrade. A page that still sends `?token=` gets one `notice` (level `error`, "reload the page") and the
close code 4001 (`token-guard.md` section 4.2).

Server -> client only. Each message is one `AgentEvent` (protocol.rs, `type` tag):
`turnStarted, textDelta, reasoningDelta, messageAppended, toolCallStarted,
toolCallFinished, approvalRequested, approvalResolved, turnFinished, sessionUpdated,
notice`, plus added variants:

- A model answer with neither text nor a tool call is not stored; the request is sent
  once more, and a second empty answer ends the turn with `turnFinished` `status:
  "failed"`, `error: "the model gave no answer (asked twice): try again, or choose
  another chat model"` (`agent::NO_ANSWER`, v0.0.2).

- `toolCallFinished.status` is `ok`, `error`, `denied`, `cancelled`, `skipped` and, since v0.0.3
  (`agent-loop.md` B.1), `notDone` (nothing changed; the text says what to do instead),
  `shown` (only displayed to the owner; nothing was changed) and `partial` (part of the job is
  done), and since OH-8 (`agent-loop.md` B.4) `unknownOutcome` (whether the effect exists is not
  known: the text names the lookup and the idempotency key) and `incomplete` (a read that stopped
  part way: never "none found"). The event's shape is unchanged; a client that does not know a status shows it as
  it shows `ok` or `error` by the text. The audit record's `status` has the same words in
  lower case (`notdone`, `shown`, `partial`, `unknownoutcome`, `incomplete`).
- A note of the daemon (`agent-loop.md` C) is stored as a message of role `user` with
  `via: "note"` and sent as `messageAppended`. Its content starts `[note from the daemon, not
  from the owner; it is not an approval]`. The UI shows it dimmed; it is never the owner's
  words (a client counts only the other `via` values as the owner's).

```json
{"type": "alertRaised", "alert": {...Alert}}
{"type": "alertUpdated", "alert": {...Alert}}
{"type": "changeRecorded", "change": {...Change}}
{"type": "settingsChanged", "settings": {...}}
{"type": "liveStatus", "sessionId": "...", "status": "connecting|live|rolling|idle|error", "detail": ""}
```
Note: `GET /api/providers` returns `{providers: [...]}` and `GET /api/tools` returns
`{tools: [{contract, group, enabled, mcp}]}` (wrapped objects, as implemented).

D-Bus (KRunner): service `org.kagent.KRunner`, path `/runner`, interface
`org.kde.krunner1` (`Match`, `Run`, `Actions`); queries prefixed `ka ` / `kagent `.
```
```
- On connect the server sends `{"type":"hello","version":"x.y.z","pendingApprovals":[...]}`.
  A socket hears every event from the moment it is open: the daemon subscribes before it answers the upgrade, and what happens before
  `hello` is sent comes right after it.
- The daemon stores a change before it sends its event, so the page puts the events that arrived during a GET over that GET's answer, and drops an
  answer when a later GET of the same thing was answered first (`web/src/reads.ts`):
  - `GET /api/state`: an older answer never brings back an answered card, removes a waiting one, or undoes a newer `turnStarted`, `turnFinished` or
    `settingsChanged`.
  - `GET /api/sessions/:id`, its `/task` and its `/subagents`: an older answer never removes a message, or undoes a newer todo list, plan flag, meta,
    task text or subagent state.
- Lagging client (broadcast `Lagged`): send `notice` level `warn` "events dropped,
  reload session" and continue.
- Ping every 20 s; close after 60 s without pong.

## 5. WebSocket `/live?ticket=<ticket>&session=<id>` (S10)

With `voice.audio = daemon` the daemon is the peer instead of a page: `POST /api/voice/start`, `/stop`, `/mute`, `GET /api/voice/state`, `/devices` and the `/ws` event `voiceFrame` (`voice-audio.md` section 6).

The ticket: `POST /api/socket-ticket {"socket": "live", "session": "<id>"}` (`session` left out for a new voice session),
bound to that socket and that session; the same Origin rule and refusals as `/ws`. A page that still sends `?token=` gets
`{"type":"status","status":"error","detail":"<reload the page>"}` and the close code 4001.

Client -> server:
```json
{"type": "start", "voice": "Kore"}                 // optional voice override
{"type": "audio", "data": "<base64 PCM16 LE mono 16 kHz>"}   // 20-100 ms chunks
{"type": "text", "text": "..."}                    // typed input into the live session
{"type": "stop"}
```
Server -> client:
```json
{"type": "status", "status": "connecting|live|rolling|idle|error", "detail": ""}
{"type": "status", "state": "live", "detail": "confirmed by voice|refused by voice|screen watch stopped"}   // no `status`: a word about the running session, never a change of its state
{"type": "audio", "data": "<base64 PCM16 LE mono>", "rate": 24000}
{"type": "transcript", "who": "user|assistant", "text": "...", "final": false}
{"type": "interrupted"}
{"type": "tool", "callId": "...", "name": "...", "state": "started|waitingApproval|done|error|denied"}
{"type": "turnComplete"}
{"type": "engine", "engine": "live|pipeline", "stt": "<provider / model>", "tts": "..."}   // after `session`; voice.md section 15
{"type": "timing", "sttMs": 640, "brainMs": 1300, "ttsMs": 520, "totalMs": 2500}        // pipeline: once per answer, at its first sound
{"type": "ignored", "text": "...", "why": "low confidence|empty|nothing heard|repeated|dropped|the screen is locked"}   // pipeline: an utterance that started no turn
{"type": "notice", "text": "..."}                                                      // pipeline: a speech provider failed, in its plain sentence
```
With `voice.engine` `pipeline` the daemon runs pipeline voice on this same socket (`voice.md` section 15); the client sends the same
messages. A typed `text` there is a turn without speech to text.
- One live socket per session; a second one gets `status:error detail:"busy"`. A phone's socket gets it while any voice session is open (`remote.md` section 6.6).
- The session ends when the client is gone (`stop`, a close, a lost socket), at any moment: also during `connecting` and `rolling`. While the
  daemon connects or waits to try again the `audio` it is sent is dropped, never sent on late; `text`, `start` and `playback` are kept (the
  last 64) and read when the connection is there.
- No live model configured -> `status:error detail:"no live model"` then close.
- The `tool` event also names `think` (states `started`, `ok`, `error`, `cancelled`),
  and a `status` carries `detail: "no chat model: the live model thinks"` when
  `routed` falls back to `live` (voice.md).

## 6. Phase 4 endpoints (S17-S33), and the coding agents (S35-S38)

Same transport, auth and error shape as section 3. `GET /api/sessions` without
`parent` hides sessions with origin `subagent`. Each listed session has `agents`, how
many of its subagents run or wait for a slot (a finished one is not counted). `GET /api/sessions/:id` returns the
phase 4 meta fields of config.md section 11 (`origin`, `parent`, `summary`,
`todo`, `planning`, `approvedPlan`). `ApprovalRequest` gains `kind: "tool"|"plan"`;
for a plan, `preview` holds the plan text.

| Area | Method path | Request | Response |
|---|---|---|---|
| skills | GET `/api/skills` | | `{skills: SkillView[]}` (enabled and disabled) |
| | GET `/api/skills/:name` | | `SkillView` with `body` |
| | POST `/api/skills` | `{name, description, whenToUse?, body}` | `SkillView` (201), user skill; a name the owner has already: 409 |
| | PUT `/api/skills/:name` | `{description?, whenToUse?, body?}` | `SkillView`; user skills only, else 409. A field left out keeps its value, and the file keeps every other line of its frontmatter (other keys, comments) |
| | DELETE `/api/skills/:name` | | 204; user and imported skills, bundled -> 409 |
| | PUT `/api/skills/:name/enabled` | `{enabled: boolean}` | `SkillView` |
| | DELETE `/api/skills/:name/project` | | `SkillView`: the skill no longer carries the project of the turn that wrote it (`skills.md` section 13); owner only; unknown -> 404. `SkillView.project` is that folder, absent when none |
| | POST `/api/skills/rescan` | | `{count}` |
| | GET `/api/skills/import-sources` | | `{sources: [{agent, path, exists, skills: [{name, description, path, realPath, installed, duplicateOf?}]}]}` |
| | POST `/api/skills/import` | `{path, names: string[], mode: "copy"\|"symlink"}` | `{imported: string[], skipped: [{name, reason}], disabled: string[]}` |
| | GET `/api/skills/sources` | | `{sources: SourceView[], catalog: [{name, url, subdir, note}]}` |
| | POST `/api/skills/sources` | `{url, ref?, subdir?, name?}` | `SourceView` plus `added: string[]` and `skipped: [{name, reason}]` (201; clones and installs) |
| | POST `/api/skills/sources/:id/sync` | | `{added: string[], updated: string[], removed: string[], skipped: [{name, reason}]}` |
| | DELETE `/api/skills/sources/:id` | `{removeSkills?: boolean}`, or `?removeSkills=true` | 204 |
| memory | GET `/api/memory` | | `{enabled, core: MemoryView[], memories: MemoryView[], stats: {files, bytes, unreviewed, withheld}}`; a `MemoryView` also has `project?` (the folder of the turn that wrote it), `notEmbedded?` (why its vector is not made, `memory.md` section 12.2) and `withheld?` (how often it was kept out of a turn since the daemon started, 12.3) `origin?` (`{from, path, hash, at}` of an imported instruction file, or `from: browser` with the page's URL of a capture, 11) and `contentHash?` (`sha256:` of the name, description, type, project and body of a held memory, which the accept sends back as `expect`); the list shows a held memory (`source: import` or `source: capture`, `reviewed: false`), the search never does |
| | GET `/api/memory/search?q=` | | `MemoryView[]` |
| | POST `/api/memory` | `{name, description?, type, content}` | `MemoryView` (201); 400 with the name of a core file, 409 when the name exists |
| | PUT `/api/memory/:name` | `{description?, type?, content?, reviewed?, expect?}` | `MemoryView`; `reviewed: true` on a capture or a held import makes it `source: user` (its origin and project kept). For a held memory (an import or a capture not accepted) `expect` (the `contentHash` of the view the owner read) is required: 400 without it, 409 and nothing changed when the text is not the one it names (`memory.md` section 11.1) |
| | POST `/api/memory/:name/forget` | | `MemoryView`; marks it `validUntil` today. Core files -> 409, unknown -> 404 |
| | DELETE `/api/memory/:name` | | 204; core files -> 409 |
| calendar | GET `/api/calendar` | | `{state: off\|connecting\|connected\|reconnect\|error, account?, calendars: [{id, name, color, writable, on}], hasClientSecret, hasMapsKey, lastReport?: {at, text, sent: [telegram\|spoken]}, error?}`; the calendars are read from Google when connected (a failure is in `error`, the state is the one after the call); never a secret |
| | PUT `/api/calendar/client` | `{clientId, clientSecret?}` (an empty secret keeps the one stored) | 204; the id goes to `settings.calendar.clientId`, the secret to the keyring; 400 for an empty id or one with spaces |
| | POST `/api/calendar/connect` | | `{url}` for the page to open in the browser; 400 without a client id and secret |
| | GET `/api/calendar/oauth/callback` | `?code&state` (or `?error`) | a small HTML page. The one calendar route without the bearer token: loopback peer only (`ConnectInfo`), and a known, unused `state` younger than 10 minutes only; the Host check still applies |
| | POST `/api/calendar/disconnect` | | 204; revokes the token at Google, deletes it, keeps the settings and the client |
| | PUT `/api/calendar/maps-key` | `{key}` (`null` forgets it) | 204; 400 for a key that is not 16 to 128 printable characters |
| | POST `/api/calendar/maps-test` | | `{ok, place?: {name, address}, error?}`: one Places search for "Ljubljana", on the map and not the web |
| | POST `/api/calendar/report` | `{deliver: boolean}` | `{text, sent: [..]}`: the report for today; with `deliver` also sent to the channels that are on |
| compaction | POST `/api/sessions/:id/compact` | | `{summary: string, keptMessages: number}`; 400 under 4 stored messages or with nothing before the last user message, 404 unknown session, 502 `summary_failed` |
| todo, plan | PUT `/api/sessions/:id/todo` | `{items: TodoItem[]}` | `{items: TodoItem[]}`; 400 `invalid_input` without `items` or for a list `todo_write` refuses, 404 unknown session |
| | POST `/api/sessions/:id/plan` | `{active: boolean}` | `{planning: boolean}`; 400 without a boolean `active`, 404 unknown session |
| workflow | POST `/api/sessions/:id/workflow` | `{name: string\|null}` (`flows.md` section 1) | `{workflow: string\|null}`; 400 for another body, 404 unknown session or workflow, 409 for the session of a subagent; `sessionMetaChanged` on a change only |
| | POST `/api/sessions/:id/messages` | `{text, via?, plan?: boolean, images?: [imageId]}` (S24, S46) | as section 3; `plan: true` or a text starting with `/plan ` starts the turn in plan mode |
| browser | GET `/api/browser/status` | | `{backend, own: {running, port, tabs}, attach: {profile, browser, port, debugging: "on"\|"off"\|"unknown", connected, tabs, detail}}` |
| | POST `/api/browser/attach/connect` | | 200 with the status after one connect attempt (waits up to 20 s for Allow), also when it failed: `attach.detail` says why (`attach.port` is a number or null) |
| | POST `/api/browser/attach/disconnect` | | 204 |
| tasks | GET `/api/tasks`, POST `/api/tasks` | | `{tasks: Task[]}`; `automations.md` (existing routes, specified there) |
| | PUT, DELETE `/api/tasks/:id` | partial `Task` | `{tasks: Task[]}` |
| | POST `/api/tasks/:id/run` | | `{tasks: Task[]}` |
| | GET `/api/tasks/:id/runs` | | `{runs: TaskRun[]}` |
| | POST `/api/tasks/:id/cancel` | | `{cancelled: boolean}` |
| | GET `/api/tasks/:id/decisions` | | `{decisions: [{at, slot, decision, reason, count?, run?}]}`, oldest first, at most 100 (`automations.md` section 10); `POST`/`PUT` of a task accept `policy` |
| | GET `/api/tasks/templates` | | `{templates: [{id, title, what, kind, schedule, scheduleText}]}` |
| | POST `/api/tasks/templates/:id` | | `{tasks: Task[]}` (201): the task of a template, paused |
| | GET `/api/tasks/preview?schedule=` | | `{schedule, scheduleText, nextRun}`; 400 when the text does not parse |
| telegram | GET `/api/telegram` | | `{enabled, configured, status, botUsername, paired, chatId, owner: {firstName, userId}, pairedAt, strangers: {count, lastAttempt}, lastError, pendingCode, pairingLockedUntil}`; a missing optional field is `null`; `strangers` counts the updates of other accounts that were refused (bots.md section 10); never the token |
| | PUT `/api/telegram` | `{enabled?, notifyAlerts?, forwardApprovals?, approvalForwardSec?, allowPrivileged?, notifyRuns?, pinRunMessage?, voiceReplies?}` | same as GET; 400 for any other key |
| | POST `/api/telegram/token` | `{token}` | `{botUsername}`: calls `getMe`; stores the token in Secret Service only when Telegram knows it: 400 for a wrong shape or a refusal, 502 `telegram_unreachable` without an answer |
| | DELETE `/api/telegram/token` | | 204; also unpairs |
| | POST `/api/telegram/pairing-code` | | `{code, expiresAt}`; 400 with no token or while switched off, 409 when a chat is paired |
| | DELETE `/api/telegram/pairing` | | 204 |
| | POST `/api/telegram/test` | | `{ok, error?}`; 200 with `ok: false` when no chat is paired |
| web | GET `/api/web/brave-key` | | `{configured}`; never the key |
| | PUT `/api/web/brave-key` | `{key}` | `{configured: true}`; 400 for a key that is not 16 to 128 printable ASCII characters without a space |
| | DELETE `/api/web/brave-key` | | 204 |
| | GET `/api/web/reader` | | `{enabled, browser, running, windowOpen, profile, warmed: [{host, at}]}`; `browser` is the path of the browser the reader would run, `null` when none is installed (`web.md` section 9) |
| | POST `/api/web/reader/open` | `{url}` | `{host}`: opens the reader's profile in a visible window on `url`; when the window closes, the host is warmed. 400 for a URL the egress rules refuse (shape, local names and addresses); 409 `busy` while a page is read or a window is open; 409 `no_browser` |
| | DELETE `/api/web/reader/sites/:host` | | 204; clears that site's cookies from the reader's profile and takes it off the list; 409 `busy`, 409 `no_browser` |
| | DELETE `/api/web/reader/profile` | | 204; closes the reader's browser, deletes its profile and empties the list; 409 `busy` |
| subagents | GET `/api/agents` | | `{agents: AgentProfileView[], invalid: [{file: string, reason: string}]}` |
| | PUT `/api/agents/:name` | `{description, model?, toolGroups?, maxIterations?, prompt, output?}` | `AgentProfileView` (201 when it creates, 200 when it changes; a field left out keeps its value); built-in names -> 409; an invalid name, a missing description, an unknown tool group, `maxIterations` outside 1..80 or a model the providers do not know -> 400 |
| | DELETE `/api/agents/:name` | | 204 |
| | POST `/api/sessions/:id/subagents/:child/stop` | | `{status}`; 404 for a subagent of another session, 409 when it ended already |
| | GET `/api/sessions/:id/answer` | | the answer fact of a subagent (agents.md section 12) or `null`; 404 for an unknown session |
| | POST `/api/sessions/:id/answer/extract` | `{profile}` | the last answer read again against that profile's contract: a fact, not stored, no model request; 404 unknown session or profile; 400 a profile without `output` |
| | GET `/api/sessions?parent=<id>` | | `SessionMeta[]` |
| hooks | GET `/api/hooks` | | `{hooks: HookView[], events: string[], samples: {<Event>: object}}` |
| | POST `/api/hooks` | Hook without `id` | `HookView` (201) |
| | PUT `/api/hooks/:id` | Hook | `HookView` |
| | DELETE `/api/hooks/:id` | | 204 |
| | POST `/api/hooks/:id/test` | `{event, sample?: object}` | `{exitCode, stdout, stderr, decision?, durationMs, timedOut, error?}` (`decision` is left out when the hook decided nothing) |
| widgets | GET `/api/widgets/:session/:id` | | `text/html; charset=utf-8`, the title percent-encoded in `X-KAgent-Title`, `Cache-Control: no-store` (bearer auth); 400 for a session id that is not plain or an id that is not a number from 1 to 200, 404 when there is no such fragment |
| diagrams | GET `/api/diagrams/:session/:id` | | `application/json`, `Cache-Control: no-store` (bearer auth): the checked form `{version: 1, title, type, evidence, ...}`, `type` one of `sequence`, `waterfall`, `flow` (`diagrams.md` sections 4 and 9.1); 400 for a session id that is not plain or an id that is not a number from 1 to 200, 404 when there is none |
| coders | GET `/api/coders` | | `{tools: CoderToolView[], profiles: CoderProfileView[], invalid: [{file, reason}], running: CoderRunView[], defaultProfile, timeoutMin}` (S35; `tools` lists every tool with its state, Codex included from S36; from S36 `profiles` also holds the owner's (`source: owner`, with `flags` and `env`), and the answer has `invalid`, `tables` (the fixed flags and environment names of each tool) and `skipSentence`). A run is stopped through `/api/sessions/:id/subagents/:child/stop`, and `GET /api/sessions/:id` returns `coder` in the meta of a run (config.md section 11) |
| | POST `/api/coders/test` | `{tool, run?: boolean}` | `{tool, installed, path, version, state, ok?, seconds?, reply?, error?}`; with `run` it starts one short real job and uses the owner's subscription (`coders.md` section 6); 400 for an unknown tool (`claude`, `agy`, `opencode`, `codex`) |
| | PUT `/api/coders/:name` (S36) | `{description, tool, mode, model?, flags?: [{flag, value?}], env?: [name], skipPermissions?, confirmSkip?, rename?}` | the profile of the owner as in `profiles` (200 for a new profile and for a change); `rename` gives it a new name. Owner only (the agent has no token for this route). A shipped name, a name that is taken, a rename of a profile a workflow definition, a project rule or `coders.defaultProfile` names -> 409 with `usedBy: [{kind, where}]`; an invalid name, a flag, value, model or environment name outside the tool's fixed table, `skipPermissions` without `confirmSkip` equal to the sentence of the page -> 400 (`coders.md` section 3.1) |
| | DELETE `/api/coders/:name` (S36) | | 200 `{deleted}`; a shipped profile -> 409; a profile that is used -> 409 with `usedBy`; an unknown one -> 404 |
| | GET `/api/coders/sessions` (S37) | `?project=&tool=&limit=` (at most 200) | `{sessions: [{tool, id, title, folder, project, updated, kagent, state}], cut, skipped: [{file, reason}]}`: the index of `coders.md` section 7.1, titles redacted; `state` is `running`, `in use`, `folder gone` or `idle`; 400 for an unknown tool |
| | POST `/api/coders/terminal` (S37) | `{tool, sessionId, project?}` | `{ok: true, terminal}`: the owner's terminal opens in the conversation's folder with `claude --resume <id>` or `codex resume <id>`, an argument list, never a shell string (`coders.md` section 7.4). Owner only (an agent token is 403). 400 for an unknown tool, a malformed id, a `project` that is not its folder, or no terminal found; 404 for an id the index does not have; 409 while a run of KAgent uses it, another program has it open, or its folder is gone |
| | GET `/api/coders/:id/review` (S38) | | `CoderReview` (`coders.md` section 8.3); 404 for a session that is not a coder run or has no review yet (it is running) |

```ts
type SkillView = { name: string; description: string; whenToUse?: string;
  source: "bundled" | "user" | "imported"; path: string; realPath: string; enabled: boolean;
  shadowed: boolean; sizeBytes: number; body?: string; uses: number; lastUsed?: string;
  symlink: boolean; updatedAt?: string; importedFrom?: { source: string; path: string; hash: string } };
type SourceView = { id: string; name: string; url: string; ref: string; subdir: string;
  commit?: string; lastSync?: string; lastError?: string; skills: [{ name: string; hash: string; syncedAt: string }] };
type MemoryView = { name: string; description: string; type: string; path: string; bytes: number;
  createdAt: string; updatedAt: string; source: "user" | "agent"; reviewed: boolean;
  validUntil?: string; supersededBy?: string; content?: string };
type TodoItem = { content: string; status: "pending" | "in_progress" | "completed"; priority: "high" | "medium" | "low" };
type TaskRun = { at: string; status: "running" | "ok" | "failed" | "cancelled" | "timeout" | "missed"; durationSec?: number;
  sessionId?: string; result?: string };
type AgentProfileView = { name: string; description: string; builtIn: boolean; source: "builtin" | "user";
  model: string; toolGroups: string[]; maxIterations: number; prompt: string };
type HookView = /* config.md section 11, Hook */;
type CoderToolView = { tool: "claude" | "agy" | "opencode" | "codex"; label: string;
  state: "installed" | "not_installed" | "not_supported" | "comes_with_s36"; installed: boolean; path: string | null;
  version: string | null; installLink: string | null; reason: string | null };
type CoderProfileView = { name: string; description: string; builtIn: boolean; source: "builtin" | "user";
  tool: "claude" | "agy" | "opencode" | "codex"; mode: "plan" | "edit"; skipPermissions: boolean; model: string; effort: string; allowedTools: string[];
  args: string[]; env: Record<string, string>; prompt: string };
type CoderRunView = { id: string; parent: string; title: string; profile: string; tool: string;
  status: "queued" | "running" | "done" | "failed" | "cancelled"; startedAt?: string; endedAt?: string; project: string };
type CoderReview = { tool: string; profile: string; project: string; branch: string | null; worktree: string | null; base: string | null;
  edited: string[]; commits: { sha: string; subject: string }[]; commitCount: number;
  changed: { path: string; added: number | null; removed: number | null }[]; changedCount: number;
  status: string; stat: string; diff: { project: string; from: string; to?: string } | null; dirtyProject: boolean;
  linesAdded: number; linesRemoved: number; removed: boolean; worktreeBytes: number | null; notes: string[] };
  // coders.md section 8.3: every name and subject is the run's data, shown as text.
```

`SkillView`: `path` is the skill's folder as found and `realPath` the same with links
resolved; `updatedAt` is when `SKILL.md` was last written (RFC 3339). Empty optional
fields are left out. `GET /api/skills` lists the skills that own their name and, flagged
`shadowed`, those they hide, without bodies; every other skills route answers with the
body. A refused write is 400 (`invalid_input`) or 409 (`conflict`).

## 7. Events added in phase 4 (`/ws`)

```json
{"type":"skillsChanged","count":12}
{"type":"memoryChanged","name":"router","removed":false}
{"type":"todoUpdated","sessionId":"...","items":[{"content":"...","status":"pending","priority":"medium"}]}
{"type":"planUpdated","sessionId":"...","active":true}
{"type":"tasksChanged"}
{"type":"taskRun","taskId":"...","run":{"at":"...","status":"ok","durationSec":42,"sessionId":"...","result":"..."}}
{"type":"subagentUpdated","sessionId":"...","child":{"id":"...","title":"..."},"status":"running|done|failed|cancelled"}
{"type":"telegramStatus","status":"off|disabled|unpaired|polling|error","detail":""}
{"type":"calendarChanged","state":"off|connecting|connected|reconnect|error"}
```

`uiCommand` `show` args gain `section` (settings section id). `notice` with level
`tasks` is no longer used once S28 is done (`tasksChanged` replaces it).

Phase 5 adds no event: a coder run is reported with `subagentUpdated`, as a subagent is
(`coders.md` section 2).

## 8. Phase 6 endpoints and events (S41-S43)

Same transport, auth and error shape as section 3. S41 opens this section; S42 and S43 add
their rows. Spec of S41: `picker.md`.

### Endpoints

| Method path | Request | Response |
|---|---|---|
| PUT `/api/sessions/:id/model` | `{model?: string\|null, reasoningLevel?: string\|null}` | `SessionMeta` |
| POST `/api/sessions` | `{title?, model?, reasoningLevel?, project?}` (`project` from S42) | `SessionMeta` (201) |
| PUT `/api/sessions/:id/project` | `{path: string\|null}` (S42) | `SessionMeta` |
| PUT `/api/sessions/:id/pin` | `{pinned: boolean}` (S42) | `SessionMeta` |
| PUT `/api/sessions/:id/title` | `{title: string}` (v0.0.3, `shell.md` section 5): the words on one line, 1 to 120 characters | `SessionMeta` with the title and `renamed: true` (the automatic titles never replace it); 400 `invalid_input` for an empty or a long title or another body, 404, 409 for the session of a subagent; `sessionMetaChanged` on a change only |
| PUT `/api/sessions/:id/archive` | `{archived: boolean}` (v0.0.3) | `SessionMeta` with `archived`; 400, 404, 409 for the session of a subagent and, when archiving, for a conversation that runs (as the delete); `sessionMetaChanged` on a change only. `GET /api/sessions` lists archived sessions too, with `archived: true` |
| POST `/api/sessions/:id/fork` | `{messageIndex, name, edit?}` (v0.0.3, `fork.md`) | 201 `{session, original}`; 400, 404, 409 while the conversation or a subagent runs, an approval waits, or the session is a subagent's, a run's or a coder's; the audit log gets one `change` line |
| PUT `/api/sessions/:id/images-notice` | (no body; v0.0.3, `vision.md` section 2) | `SessionMeta` with `imagesNoticeShown: true`; 404 for an unknown session; `sessionMetaChanged` on the first call only |
| GET `/api/sessions?project=<path>` | (S42) | the top-level sessions of that folder, newest first, as the plain list |
| GET `/api/projects` | (S42) | `{roots: string[], projects: [{path, name, agentsMd: boolean, autoStart: boolean}]}`; `added` entries carry `autoStart` too: a move to todo starts a plan there (`factory.md` section 12.11) |
| GET `/api/models` | | as `models.md` section 4; each model of every list also has `providerId` and `providerName` |
| GET `/api/sessions/:id/background` | (S43) | `{tasks: BackgroundTaskView[]}`: the background shell tasks of that session, running first in the order they started, then ended ones, the one that ended last first; at most 50 |
| GET `/api/background/:taskId/output?tail=4000` | (S43) | `{task: BackgroundTaskView, output: string}`: the last `tail` characters, through the redactor of the token guard |
| POST `/api/background/:taskId/stop` | (S43) | `BackgroundTaskView` (the task as it is after the stop, `killed`) |

The two writes are checked by one function, before anything is written:

- A key left out keeps its value; `null` or `""` clears it. A refused request changes
  nothing and makes no session.
- 404 `not_found` "session <id> not found" (PUT only).
- 409 `conflict` "the session of a subagent takes the model of its job: it cannot be
  changed" for a session with origin `subagent` (PUT only).
- 400 `invalid_input`: a body that is not an object, a key other than `model` and
  `reasoningLevel` (and `title` on POST), or a value that is neither a string nor null
  ("expected an object with model and reasoningLevel (strings, or null to clear)"); a
  model that cannot be used ("model '<ref>' cannot be used: <reason>", the reason being
  `unknown model`, `provider switched off`, `model switched off` or `not a chat model`);
  an effort the answering model does not offer ("model '<ref>' has no effort '<level>' (it
  offers: low, medium, high)" or "(it offers none)"). The answering model is the `model` of
  the body, else the session's, else `settings.chatModel`; with none of the three an effort
  is refused with "effort '<level>' needs a model: pick a model first".
- When `model` is given and `reasoningLevel` is not, a stored level the new model does not
  offer is cleared.
- Nothing changes and no event goes out when the meta would be the same.

The folder and the pin (S42, `sidebar.md` section 3):

- `PUT .../project`: `{path: null}` or `{path: ""}` detaches. A path that starts with `~/` is
  expanded and `canonicalize` gives what is stored. 400 `invalid_input`: no `path` key or a
  value that is neither a string nor null ("expected {path: a folder, or null to detach}"); a
  path neither absolute nor `~/...` ("path must be absolute, or start with ~/"); not a
  directory ("not a directory: <path as given>"); KAgent's own `<config>` or `<data>`, or
  inside them ("<path> is KAgent's own folder (<config> or <data>): a conversation cannot be
  attached to it"). 404 "session <id> not found". 409 `conflict` "the session of a subagent
  cannot be changed: it has the folder of the session that started it". The same path again
  changes nothing and sends no event; `updated_at` stays.
- `PUT .../pin`: 400 "expected {pinned: true or false}"; 404; 409 "the session of a subagent
  is not in the list: it cannot be pinned".
- `POST /api/sessions` with `project`: the checks of the PUT run first; a refused create makes
  no session.
- `GET /api/sessions?project=` with `parent` too: 400 "give parent or project, not both".
- `GET /api/projects`: the projects of `coders.md` section 3 (the roots of
  `settings.desktop.projectRoots`, empty: the built-in ones); `agentsMd` is true when
  `<path>/AGENTS.md` is a regular file. It also answers `added` (the registry of `config.md` section 30, in file order:
  `{path, name, addedAt, hidden, coderProfile, note}`) and `available` (the `projects` entries that are not added, same shape as
  `projects`). `projects` is unchanged.
- `POST /api/projects` `{path, name?}`: adds the folder; the answer is the entry (201). `path` goes through the same check as a
  session's folder (absolute or `~/`, a directory, not KAgent's own folders); `name` defaults to the folder's name. 400 for a bad
  path or name; 409 "already added" for a path that is in the file, 409 "the name is taken" for a name used (ignoring case).
- `DELETE /api/projects/{name}`: removes the entry, by its name (URL-encoded); 204; 404 for an unknown name. Nothing else changes:
  sessions, tickets and memories of that folder stay and resolve by the folder's path.
- `PATCH /api/projects/{name}` `{hidden?, name?, coderProfile?, note?}`: changes the named fields of the entry (by name, ignoring case) and nothing
  else; at least one field. The answer is the entry (200). `hidden`: boolean. `name`: the rules of a name on add (1 to 60 characters, no control
  characters, trimmed); the same name with other letters of the same entry is allowed (a rename of its case); a name another entry has
  (ignoring case) is 409 "the name is taken". `coderProfile`: a string of at most 80 characters without control characters; empty is the global
  default profile (the name of a profile is not looked up here: a profile removed later falls back to the default at the run). `note`: a string
  of at most 2000 characters (newlines allowed, other control characters not). 400 for a body that is not an object of these fields, an unknown
  key, an empty object or a wrong type or length; 404 for an unknown name. Every field is checked before one is written. A hidden project keeps its
  sessions, tickets and memories and is only not listed in the side menu (`sidebar.md` section 12.1). Renaming does not touch sessions, tickets or
  memories: they resolve by the folder's path.
- Owner routes only: an agent token gets 403 like on the rest of `/api` (the walk of `agent-integration.md` section 11).

### Events

```json
{"type":"sessionMetaChanged","sessionId":"...","meta":{/* SessionMeta */}}
```

The whole meta after the file was written, so a window applies it without reading anything
(S42 reuses it for the folder and the pin).

### S43: background tasks and notices

`BackgroundTaskView` is `{id, sessionId, command, status: "running"|"done"|"failed"|"killed", exitCode: number|null, startedAt, seconds, outputFile}`; `seconds` stops counting when the task ends.

- `tail` is absent (4000) or a whole number from 100 to 20000; anything else is 400
  `invalid_input` "tail must be a whole number from 100 to 20000".
- 404 `not_found`: "session <id> not found" for the list; "no background task '<taskId>'" for the
  other two (unknown, or ended long ago and forgotten: the registry keeps the latest 200).
- 409 `conflict` on stop: "the task already ended (<status>)".

```json
{"type":"backgroundTask","taskId":"bg_1a2b3c4d","sessionId":"...","status":"running|done|failed|killed"}
{"type":"mediaJob","jobId":"mj_1a2b3c4d","sessionId":"...","state":"running|downloading|done|failed|...","artifact":"9f3a..."}
{"type":"notice","level":"info|warn|error","text":"...","key":"provider:gemini:quota","sessionId":"...","kind":"error|recovery|info"}
```

`mediaJob` goes out at every change of a media job's state (`media.md` section 9.2); `artifact` only with `done`.
`backgroundTask` goes out at the start (`running`), on a stop (`killed`) and at the end (`done`,
`failed`), before the notification of the task reaches its session; a killed task still tells
no session. `notice` gained `key`, `sessionId` and `kind`, each left out when it has no value
(an old client ignores them; `notices.md`):

- `key` is what makes two notices the same one: `provider:<id>:<class>` with class `quota`,
  `key`, `busy`, `down` or `other` (the class of the error that sent the turn to `fallbackModel`),
  `hook:<name>`, `calendar:reconnect`, `calendar:report`. A notice with no key is never merged.
- `kind` is `error` (a `warn` or `error` level), `info`, or `recovery`: the loop sends `recovery`
  with the key of the error when the model that failed answers again ("<model> answers again"),
  once, and never without a previous error.
- `sessionId` is set when the notice belongs to a turn (a fallback, a refused choice of model).

## 9. Local models (S47)

Spec: `local-models.md`. Same transport, auth and error shape as section 3.

| Method path | Request | Response |
|---|---|---|
| GET `/api/local-models` | | `{ollama: {reachable, version, baseUrl}, gpu: {name, vramTotalMb, vramFreeMb, source} \| null, ramTotalMb, installed: [{id, sizeMb, jobs, listed, ref, usedFor}], recommended: [Recommended], pulls: [Pull]}` |
| POST `/api/local-models/pull` | `{id}` | 202 `{id, pulls}` for a model Ollama already has but Settings -> Models does not list, once its row is added (no byte is downloaded); a model Ollama does not have is 409 with the sentence that Ollama's store is outside the models folder (models-folder.md section 12) and nothing is queued |
| DELETE `/api/local-models/pull/:id` | | 204: stops the running pull (Ollama keeps the partial layers, a later pull resumes), takes a queued one out of the queue, or dismisses a failed row |
| DELETE `/api/local-models/:id` | | 204: removes an installed model of the list from Ollama and its row from the Ollama providers |

Local OCR (`ocr.md` section 10.4), same transport and auth:

| Route | Body | Answer |
|---|---|---|
| GET `/api/ocr` | | `{engine, images, canRead, ocria: {state, installed, step, progress, error, sizeMb, licence, licenceSummary, licenceUrl}, tesseract: {installed, version, slv, slvInSystem, tessdata: {state, progress, error, installed, sizeMb}}}`; `state` is `notInstalled`, `downloading`, `paused`, `installing`, `installed` or `failed`; `licence` is the text of the model's `LICENSE` once it is on disk |
| POST `/api/ocr/install` | `{what: "ocria"\|"tessdata", licenceAccepted?}` | 202 `{what}`; 400 for `ocria` without `licenceAccepted: true`; 409 when it is installed, being installed, the daemon runs on the test seam, or a file of it is in the old folder (the Move brings it, models-folder.md section 13); `GET /api/ocr` gives `inOldFolder` (a path or null) on `ocria` and `tesseract.tessdata` |
| DELETE `/api/ocr/:what` | | 204 (`ocria` or `tessdata`) |
| POST `/api/ocr/read` | multipart field `image` (PNG, JPEG or WebP, 20 MB) | the page: `{text, markdown?, lines: [{text, bbox, confidence}], width, height, engine, ms, lowConfidence, note?, plain}`; 409 when no engine is installed, 415 for another type, 413 over the limit |

The event `ocrChanged` (no fields) says to read `GET /api/ocr` again. The files come down as downloads of the group `ocr` in `GET /api/local-models/downloads`.

`Recommended` is the entry of `config/local-models.json` (`id`, `name`, `jobs`, `sizeMb`, `vramMb`, `context`, `tools`,
`languages`, `note`, `engine`) plus `downloadable` (false for speech to text), `fit` (`fits`, `tight`, `tooBig`, `slow`),
`fitNote` (null, or "<n> MB are in use by other programs at the moment" when the model needs more than is free now),
`recommendedFor` (the jobs it is the pick of: the largest that `fits`, preferring the owner's `persona.language`; for chat only
models with `tools`), `installed`, `installedId` (Ollama's name, e.g. `nomic-embed-text:latest`), `ref` (`provider::id`, null while
Settings -> Models has no row for it) and `usedFor` (the settings that name `ref`: `chatModel`, `fastModel`, `fallbackModel`,
`visionModel`, `liveModel`). `Pull` is `{id, state: "queued"|"pulling"|"failed", doneMb, totalMb, error?}`; a finished pull is
an installed model and a cancelled one is gone. The "Use for ..." buttons are `PUT /api/settings` with the existing keys.

Refusals: POST pull is 400 for an id outside the shipped list or a speech model ("KAgent downloads only the recommended list"),
409 when Ollama is not reachable, the model is installed, it is already queued or running, or the disk is short ("<n> MB are free
where Ollama keeps its models and <m> MB are needed"; the check is skipped when Ollama is not on this machine, and when the free
space cannot be read). One pull runs at a time; the others wait. DELETE pull is 404 when nothing is queued, running or failed
under that id. DELETE model is 400 outside the list, 404 when not installed, 409 while a setting names it ("choose another model
for that first") or Ollama is down, 502 when Ollama refuses. Ollama's own address is the Ollama provider's base URL (without
`/v1`), else `http://127.0.0.1:11434`; where the models live is `OLLAMA_MODELS`, else `~/.ollama/models`, else
`/usr/share/ollama/.ollama/models`.

When a pull ends well the daemon runs Fetch models on the Ollama provider (added from its template at that point when the owner
has none) and gives the new row `enabled: true`, the roles of its jobs (`chat` and `vision` are the `chat` role, `vision` with
`supportsImage`; an embedding has none) and, for a chat model, `supportsToolCall` and `contextWindow` from the list. A row that
already existed is only switched on. Nothing is made the Brain or anything else.

```json
{"type":"localModelsChanged","pulls":[{"id":"gemma3:4b","state":"pulling","doneMb":812,"totalMb":3300}]}
```

`localModelsChanged` carries the whole `pulls` list: at every change of state, and while a download runs at most twice a second.
A window reads `GET /api/local-models` again when a pull leaves the list (the installed models changed).

### 9.1 The model library (`local-models.md` sections 8 to 14)

`GET /api/local-models` also answers `gpus` (every card, in order), `vramSumMb`, `ramFreeMb`, `modelsDir`
(`{path, setting, isDefault, exists, freeMb}`), `runtimes.llamaServer` (`{installed, available, yours, path, source, options, missing, hint, router,
foreign, units, setup}`, `local-models.md` sections 13.1, 13.1a and 13F.8) and,
on each `recommended` row, `placement` (`{class: oneCard|allCards|offload|cpu|tooBig, needMb, gpuMb, ramMb, offloadPossible, note}`)
and `sparse`; `?offload=1` places any model partly in RAM. `gpu` stays the largest card. Every route below needs the daemon token;
every refusal is the error shape of section 3 (400 invalid, 404 missing, 409 the state says no, 502 the Hub or Ollama failed).
None of them is reachable from a tool: a download, a registration or a server starts with the owner's click on the page.

| Method path | Request | Response |
|---|---|---|
| GET `/api/local-models/library[?offload=1]` | | `{dir, added, files: [{path, name, sizeMb, source: downloaded\|disk, header, headerError, sizeLabel, roles, hasProjector, sparse, placement, ollama: {registered, name}, needsLlama, router: {id, status, failed, exitCode} \| null, measured}]}` |
| POST `/api/local-models/library/add` | `{path}` | 200 `{path, found}`: a `.gguf` file or a folder (three levels); 400 says why |
| DELETE `/api/local-models/library/add` | `{path}` | 204: forgets an added path, the file stays |
| DELETE `/api/local-models/library/file` | `{path, sizeMb}` | 204: a file under `models.dir`, after the owner saw its size (409 when it differs); unregisters it first |
| DELETE `/api/local-models/catalog` | `{id, sizeMb}` | 204: a llama entry of the list (local-models.md section 13B.4): unloaded from the router first, then its files deleted; 400 not a llama entry, 404 not installed, 409 the size differs, a setting names it, the router could not unload it (nothing deleted) |
| POST/DELETE `/api/local-models/library/ollama` | `{path, name?}` / `{path}` | POST: 409 with the sentence that Ollama's store is outside the models folder (Register would copy the file there; models-folder.md section 12). DELETE: 204, unregister a file registered before (409 while a setting names it) |
| GET `/api/local-models/router` | | `{state: notInstalled\|stopped\|starting\|running\|failed, port, error, restarts, skipped, models: [{id, path, status, failed, exitCode}]}` (`local-models.md` section 13.7); never starts the router or wakes a model |
| POST `/api/local-models/router/load` | `{model}` | 202: starts the router when needed, then loads the preset; 404 not a preset, 409 llama-server not installed |
| POST `/api/local-models/router/unload` | `{model}` | 204 once the model's process ended; 409 the router is not running or the model is not loaded |
| POST `/api/local-models/router/start`, `/stop`, `/restart`, `/free` | `{force?}` for stop | 204, 204, 200 `{waiting}`, 200 `{unloaded, failed}`; 409 says why (`local-models.md` section 13.7a) |
| GET `/api/local-models/strata` | | `{services, op}`: the saved services of the owner's Strata (`local-models.md` section 13H.2) |
| POST `/api/local-models/strata/{what}` | `{service}`, or `{path, name, context, downloadGb?}` | `start`, `restart`, `add` 202; `stop`, `free` 204; `plan` 200 `{service, title, port, downloadGb, text}`; 404 another word or service; 409 says why |
| POST `/api/local-models/library/measure` | `{path}` | 200 `{tokensPerSecond, memoryMb, at}` |
| GET `/api/local-models/folder` | | `{path, state, message, freeMb}`: `state` is `ready`, `missing`, `changed` or `unsafe` (models-folder.md section 2); `message` is the one sentence when it is not ready |
| POST `/api/local-models/folder` | `{path}` | 200 the new state. The owner's change of `models.dir` through the one way to change settings (the same checks as `PUT /api/settings`): 400 a refused value or a folder that does not exist, is not a folder or is not safe (KAgent never makes it), 409 a download, a migration, a training run or an OCR install is going. The router stops and starts again from the new folder (`models.routerAtStart`). Agent tokens get 403 |
| POST `/api/local-models/folder/repin` | `{confirm: true}` | 200 the new state. Use the folder that is there now (`changed`: another disk at the same path); 409 busy as above, or the folder is not usable |
| GET `/api/local-models/folder/move` | | The Move's plan (models-folder.md section 8.1); it reads only: `{planId, folder: {path, state, message}, previous: {path, state, message} \| null, files: [{from, to, sizeBytes, how: rename\|copy, kind: hf\|fromOllama\|trained\|kagent\|speech\|ocr, base: folder\|previous\|data}], skipped: [{path, why}], totalBytes, copyBytes, neededMb, freeMb, enoughRoom, stopsRouter, busy: null \| "<why a start is 409>", run: <the run below> \| null}`. `files` is empty and `busy` says why when the folder is not ready |
| POST `/api/local-models/folder/move` | `{planId}` | 202 `{id}`: the owner's click starts the Move of the plan with that id. 400 no `planId`; 409 the folder is not ready, a download, a migration, a training run, an OCR install or another Move runs, the list changed since (`look again`), nothing to move, or not enough room. Agent tokens get 403 |
| GET `/api/local-models/folder/move/status` | | `{run: null}` or `{run: {id, state: running\|done\|cancelled\|stopped\|failed\|interrupted, startedAt, endedAt, error, current: {from, to, sizeBytes} \| null, movedBytes, files: [{from, to, sizeBytes, how, state, why}]}}`. A file's `state` is `planned`, `linking`, `copying`, `copied`, `verified`, `placed`, `duplicate`, `sourceGone`, `recorded` (moved), `skipped` or `failed`. The page asks it every 2 s while `state` is `running`; the end is also a notice |
| POST `/api/local-models/folder/move/cancel` | | 204: the Move stops after the file it is moving (that file ends consistently); 409 when no Move runs |
| GET `/api/local-models/downloads` | | `{downloads: [Download]}` |
| POST `/api/local-models/downloads` | `{repo, file}` | 202 `{rows: [Download], linked: [path]}`: one row per file to fetch, every shard of a split model (`file` names the first), and the shards already on disk that were hard linked (local-models.md section 13B.3); 400 a bad name, 409 gated without a token, no checksum, no space, already there, a set the Hub lists incomplete, a file the Move would bring from the old folder (models-folder.md section 13), 404 not on the Hub |
| POST `/api/local-models/downloads/:id/pause`, `/resume` | | 204 |
| DELETE `/api/local-models/downloads/:id` | | 204: stops and deletes the `.part` |
| GET `/api/local-models/hub/search` | `?q=&sort=downloads\|recent&cursor=` | `{items: [{id, author, downloads, likes, createdAt, license}], next, direct}` |
| GET `/api/local-models/hub/repo` | `?id=author/repo[&offload=1]` | the dialog: facts, `license: {id, warnings}`, `gated`, `tokenSet`, `card` (text), `files: [{file, sizeMb, quantisation, sha256, parts, placement, downloadable, reason, exists, recommended?}]`, `companions`, `storedIn`, `link` |
| GET/PUT/DELETE `/api/local-models/hub/token` | `{token}` | `{set}` / `{set}` / 204; the token is never returned |
| GET `/api/local-models/picks[?offload=1]` | | `{picks: [{repo, note, license, licenseWarnings, added, sparse, files: [{file, sizeMb, label, placement, downloaded, measured}]}]}` |
| POST, PUT, DELETE `/api/local-models/picks` | `{repo, file?, note?}`, `{repo, note}`, `{repo}` | 201 / 204 / 204 |
| POST `/api/local-models/picks/seed` | | `{added}`: the suggestions of `config/model-picks.seed.json` that are not in the list |
| GET `/api/local-models/migrate` | `?folder=` | the dry run of moving Ollama's models to llama.cpp (`local-models.md` section 13D.2), reads only: `{planId, ollamaFolder, folderFound, candidates, ollamaRunning, router: {installed, providerId}, models: [{name, digest, sizeMb, kind: chat\|vision\|embedding\|unknown, action: link\|copyIfAllowed\|alreadyInLibrary\|alreadyMigrated\|skip, reason, target, presetId, projector: separate\|none\|maybeMerged, chatTemplate, split}], refs: [{at, old, new, why}], projectRules: [{folder, providers, add}], providers: [{id, name, local, enabled, disableAfter, keptBy}], ownerValues: [{ref, values}], notes, diskNeededMb, freeMb}` |
| POST `/api/local-models/migrate` | `{planId, copy, folder}` | 202 `{id}`; 409 the preview changed (another `planId`) or a migration runs; 400 no folder, nothing to move |
| GET `/api/local-models/migrate/runs` | | `{runs: [Run]}`, newest first |
| GET `/api/local-models/migrate/:id` | | `Run` |
| POST `/api/local-models/migrate/:id/cancel` | | 204; 409 not running, or the run is undoing (an undo is not cancelled) |
| POST `/api/local-models/migrate/:id/continue` | | 202 `{id}`: apply again (an interrupted, cancelled, failed, `filesOnly` or `waiting` run whose last attempt was an apply or a continue); 409 a run is active, the run is undone, or its last attempt was an undo (the only way on is Undo again) |
| POST `/api/local-models/migrate/:id/undo` | `{deleteLastCopy}` | 202 `{id}`; 409 a run is active, or a newer run is not undone ("undo the newer run first") |
| DELETE `/api/local-models/migrate/:id/backup` | | 204: the run's `backup/` is deleted (the owner's click, like apply, continue and undo: it holds copies of the settings and keys); 409 while the run is active |
| GET `/api/local-models/runtime` | | the machine as the setup sees it (`local-models.md` section 13F.9): `{facts, backend, why, stop, active, previous, recordError, source, path, folder, phase: idle\|downloading\|installing\|failed, report, foreign: [{pid, program, ports, unit, scope, children, stop, vramMb}], units}`; reads only, nothing is sent to a foreign server |
| GET `/api/local-models/runtime/setup` | `?tag=` (none: the pinned build; `newest`; or `b<digits>`) | the dry run of "Set up llama.cpp": `{tag, pinned, digestNote, backend, why, stop, assets: [{name, size, sizeMb, sha256}], host, folder, staging, diskNeededMb, diskFreeMb, writes, foreign: [{pid, program, ports, unit, scope, children, stop, vramMb}], foreignHeldMb, graphicsFreeMb, loadTestNote, foreignNote, active, planId}`; changes nothing; 400 a bad tag, 502 GitHub could not be read |
| POST `/api/local-models/runtime/setup` | `{planId, routerAtStart}` and nothing else (400) | 202: the archives are downloaded, checked, unpacked and proved, then the router starts and one token is tried; 409 the plan is not one that was shown, the plan changed, a setup runs (also a second click while the first one starts), or another KAgent holds the lock |
| POST `/api/local-models/runtime/rollback` | | 200 `{active, previous}`: the earlier build is checked and proven first; 409 no earlier build, it fails its check, or a setup runs |
| DELETE `/api/local-models/runtime` | | 204: KAgent's router stops, `<data>/llama/{builds,staging,installed.json}` are removed; 409 a setup runs |

The five llama.cpp setup routes are on the owner-token router only, each an owner click; no tool, settings key or `/api/agent/*` route reaches them (`local-models.md` section 13F.9, 13F.12).

`Download` is `{id, repo, file, dest, sizeBytes, sha256, doneBytes, state: queued|downloading|paused|verifying|failed, error?}`.
`modelDownloadsChanged {downloads}` carries the whole list at every change of state and at most twice a second while one runs;
`localModelsChanged` also goes out when a server starts, stops, fails or a speed is measured (with an empty `pulls` when none runs).
`llamaSetupChanged` (`{"type":"llamaSetupChanged"}`) goes out when the llama.cpp setup changes phase, finishes, or a build is rolled back or removed (`local-models.md` section 13F.9); the page reads `GET /api/local-models/runtime` and the view again.
`Run` is `{id, state: running|filesOnly|waiting|done|failed|cancelled|interrupted|undoing|undone, step, startedAt, endedAt, folder, copy,
attempt: apply|continue|undo, progress: {model, doneBytes, totalBytes} | null, error, report: Report | null, backup: {path, present}, newest}` (`attempt` is the kind of the last attempt); `Report` is `{models: [{name,
target, how: link|copy|null, presetId, loaded, result: moved|kept|failed|skipped, reason}], refs: [{at, old, new, result: rewritten|kept|left,
why}], projectRules: [{folder, added}], providers: [{id, disabled, keptBy}], restore: [command], undo: [{kind: provider|rules|ref|file, what, result: undone|left, why?}]}`. `ollamaMigrationChanged {run}` carries the
run at each change of state and at most twice a second while files are hashed. The routes are the owner's only (no agent or MCP route,
no tool, no setting reaches them; `local-models.md` section 13D.5).
`models.dir` and `models.idleMinutes` are saved with `PUT /api/settings {models: {...}}` from the page (a protected key of the
`settings` tool).

## 10. Screen watch (S48)

Spec: `screen-watch.md`. Same transport, auth and error shape as section 3.

| Method path | Request | Response |
|---|---|---|
| GET `/api/screen-watch` | | The running watch (`screen-watch.md` section 1, plus `minutes`, `paused`, and `reason` once it failed), or `null` |
| DELETE `/api/screen-watch` | | 200 the watch as it ended (`state: "stopped"`); 404 "no screen watch is running" |
| GET `/api/screen-watch/model` | | `{model, server, refusal}`: the local vision model a watch would use and where it runs, or `model: null` and the refusal that names Settings -> Models -> Download models (the card of the settings page reads it) |

```json
{"type":"screenWatchChanged","watch":{"id":"w_1a2b","state":"watching","looks":42,"lastNote":"still compiling (312/480)"}}
```

`screenWatchChanged` carries the whole watch: at every change of state (the start, paused or resumed, the interval doubled, the
end with its final `state`) and, while it watches, at most every 5 s with `looks` and `lastNote`. A watch is over for a window when
`state` is not `watching`; a window reads `GET /api/screen-watch` at its start and every 30 s while a chip shows, so a missed event
neither hides a watch nor leaves a chip behind. `POST /api/stop-all` (the kill switch), the tray's Stop and KRunner's `stop` end the
watch too; the tool and these routes are the only ways to start or end one. The watch is in memory only; the daemon keeps a file
`<data>/screen-watch.json` (the watch as JSON: goal and session, never a frame) while one runs, so that a restart can tell its session.

## 11. Usage and limits (v0.0.3)

Spec: `usage.md`. Same transport, auth and error shape as section 3.

| Method path | Request | Response |
|---|---|---|
| GET `/api/usage` | | `{providers: [{id, name, local, limits: [Limit], tightest: Limit \| null, today: Totals, month: Totals, models: [{model, today: Totals, month: Totals}], knownLimits: [{window, unit, total}], checkedAt: string \| null, quota: Quota \| null}]}` for every provider, in their order; a read also asks the quota endpoints whose last answer is older than 5 minutes (`usage.md` section 15.2) |
| POST `/api/usage/refresh` | `{provider}` | `{asked: true}`, or `{asked: false, waitSeconds}` within 30 s of the last ask of that provider; 404 for an unknown provider; 400 for one with no quota endpoint, no key, or switched off. The answer comes with `usageChanged` |

`Limit` is `{id, name, used: number \| null, total: number \| null, unit: "requests"\|"tokens"\|"usd"\|"credits", resetsAt: string \| null, source:
"provider"\|"kagent", level: "fine"\|"close"\|"nearlyOut"\|"out", scope?: "freeModels", note?: string, askedAt?: string, stale?: true}` (`usd`: `used` and
`total` are whole cents: a budget or a plan's allowance; `credits`: whole hundredths of a credit: a key's credit; `scope`: only models whose id ends in `:free`, not in
`tightest`; `note`: a fixed word, "resets weekly"; `askedAt`: said by the quota endpoint at that time; `stale`: asked more than 45 minutes ago, never `out` for the gate).
`Quota` is `{kind: "openrouter_key", who, askedAt: string \| null, stale, noLimit, usage: {total, today, week, month, byok} \| null (credits), refused: [string], error: string \| null, backoffSeconds: number \| null}`;
`null` for a provider whose template names no quota endpoint (`usage.md` section 15.6); `Totals` is `{requests, inputTokens, outputTokens, costUsd: number \| null}` (`costUsd` is the sum of the costs the answers
reported, null when none did; `usage.md` section 9). A provider row also has `billedFrom: string \| null` (where the latest answer that said
so was billed).
`checkedAt` is when the last answer that carried a limit was seen. A local provider has `limits: []`. No key, token or header value
is in any answer.

Changes to earlier answers (additions only):

- `GET /api/providers` rows gain `local` (the daemon's one rule for a local provider, `kagent_providers::is_local_url`) and
  `tightestLimit` (the tightest `Limit` or `null`).
- `GET /api/models` rows (`chat`, `fast`, `vision`, `live`) gain `local` and `free` (the model id ends in `-free`, or its provider's list
  says both prices are 0), which the model chooser (`chooser.md`) reads; and `locked`, `lockedReason` (a free model of OpenCode that
  has not answered this owner's key: listed, not selectable) and `price` (`{input, output}` in USD per million tokens, or null).
- `GET /api/providers` rows' models gain `apiType` (null: the provider's), `effectiveApiType`, `details` (`models.md` section 14) and
  `locked`; `PUT /api/providers/:id` `models[]` takes `apiType` (a format, or `null`; `models.md` section 11).
- `GET /api/memory/embedding`: `{model, known, candidates, index: {total, indexed, stale, refused}}` (`memory.md` section 9; `refused`: memories a project's rule keeps from the embedding model, section 12.2).
- The known limits are saved with `PUT /api/settings {"usage": {"knownLimits": {"<provider>": [{"window": "minute"|"day"|"month",
  "unit": "requests"|"tokens", "total": 1500}]}}}` (`config.md` section 15).

```json
{"type":"usageChanged","provider":"gemini"}
```

`usageChanged` is sent at once when a limit of the provider appeared, went away or changed level, and otherwise at most every 30
seconds per provider while answers keep coming (the counters moved). A window reads `GET /api/usage` again.

## 12. Tickets, diffs and steering (v0.0.3)

Specs: `tickets.md`, `diff.md`, `steering.md`. Same transport, auth and error shape as section 3.

| Method path | Request | Response |
|---|---|---|
| GET `/api/tickets` | query `project` (a path or `inbox`), `state`, `label`, `q` | `{projects: [{id, path, name, prefix, count, autoStart}], tickets: [Ticket]}`; a listed ticket may carry `desk` (`factory.md` section 12.11); every Ticket the routes send carries `missing: [{item, question}]` while it is not ready (`factory.md` section 8.3) |
| POST `/api/tickets` | `{project?, title, description?, state?, priority?, labels?, parent?, links?, assignee?, doneWhen?, kind?}` | `201` Ticket; 400 for a folder that is not one, a limit, a bad field; 409 at 500 tickets |
| POST `/api/tickets/:key/comments` | the same body (owner only, no agent route) | `202 {via: "ticket", state: "noted", comments, notes}`: the comments on the ticket's diff become one note `by: owner` of the ticket; 400, 404, 409 when the ticket holds 200 notes (`diff.md` section 10) |
| PUT `/api/tickets/:key` | any of those but `project`, and `note?`, `textIsMine?: true` (the text of a captured ticket is the owner's own now: `factory.md` 12.3) | Ticket; 404 unknown key |
| DELETE `/api/tickets/:key` | | `204`; 404 |
| GET `/api/tickets/:key/related` | | `{key, related: [{kind, id, title, state?, why, score}], truncated}`: related work from local stores, `tickets.md` section 11; 404 |
| POST `/api/tickets/check` | `{kind?, project?: path or null, doneWhen?: [string]}` | `{ready, missing: [{item: "project"\|"doneWhen", question}]}`: the daemon's check of a draft, nothing stored (`factory.md` section 8.3); 400 for another field |
| POST `/api/tickets/:key/move` | `{project, kind, doneWhen?}` | `{ticket, from}`: an Inbox ticket into a project as a new ticket (`factory.md` section 12.11); starts nothing where the project's switch is off or the text is not the owner's; 403 `not_the_window` (no KAgent `Origin`, a Paired device) and for an agent token; 409 for a ticket that is not in the Inbox, is closed or is being worked on; 400 `not_ready`. No agent or MCP route |
| POST `/api/tickets/:key/align` | `{mark, action: "accept"\|"dismiss"}` | the Ticket without that mark (`tickets.md` section 12); 404 unknown key or mark; the owner's token only (an agent token is 403) |
| GET `/api/tickets/:key/jira` | | the Jira mirror of the ticket (`tickets.md` section 16.3): `{enabled, project, issueType, site, backend, canWrite, why?, preview: {summary, description, digest, removed}, jira}`; no request to Jira; 404 |
| GET `/api/tickets/:key/jira/remote` | | Jira's issue now, as text: `{key, summary, status, description, digest}`; 403 `mirror_off`, 409 `not_mirrored` or `site_changed`, the errors of a Jira read. Changes nothing |
| POST `/api/tickets/:key/jira/create` | `{digest, site}` | the Ticket with `jira`: one issue per ticket, ever (`tickets.md` 16.4); 403 `not_the_window` (no KAgent `Origin`) or `mirror_off`, 409 `busy`, `already_mirrored`, `changed`, `site_changed`, `unsupported`, `jira_not_configured`. The owner's token only |
| POST `/api/tickets/:key/jira/update` | `{digest, site, remoteDigest}` | the Ticket; summary and description pushed again; 409 `not_mirrored`, `remote_changed` and the codes of create. The owner's token only |
| GET `/api/tickets/signals` | | `{signals: [{id, key, kind: "stale"\|"reopened"\|"files"\|"plan", what, at, new}], proposals: [{id, key, kind: "priority"\|"plan", what, from?, to?}], workerSignals: [{key, worker, kind: "silent"\|"looping"\|"off_scope"\|"over_budget"\|"steered_ignored", what, at}], truncated, recordBroken?}`: facts only, no model call, said once (`new`; `workerSignals` are live: not said once, not written down, none for a worker that ended, fixed words and numbers only), the owner's token only (`tickets.md` sections 15 and 15.1) |
| POST `/api/tickets/signals/set-aside` | `{}` | `{ok, setAside}`: a damaged `ticket-signals.json` is moved beside it to `ticket-signals.json.damaged-<time>` (the name in `setAside`), never deleted; 409 when the record can be read or there is none; 400 for a body that is not `{}`; the owner's token only (`tickets.md` section 15) |
| POST `/api/tickets/proposals` | `{id, action: "accept"\|"refuse"}` | `{ok, ticket?}`: accept sets the priority (or starts the desk's plan), refuse is remembered; 404 unknown id, 409 when the desk refuses; the owner's token only (an agent token is 403) |
| GET `/api/tickets/:key/desk` | | the desk's state of the ticket and its plan (`factory.md` section 5.4); 404 |
| POST `/api/tickets/:key/desk/plan` | `{}` | the desk's state (also after a build ended, phase `built`); 409 while a plan is made or a build runs, for `machine`, a refused rule, the day's cap (`factory.md` 5.7) |
| POST `/api/tickets/:key/desk/go` | `{planHash, build?: "single" \| "team"}` (`build` absent: `desk.build`; `factory.md` section 7) | the desk's state with `buildRun`; 409 `stale` when the ticket or the plan changed after the plan was read, 409 when no plan waits; the engine's 400 for a project it cannot build in (`factory.md` 5.6); for a `self` ticket also the bar of `factory.md` section 10.7 (409 one at a time, the day's cap, the team for a `security` ticket; 400 a workflow without worktrees). The owner's token only |
| POST `/api/tickets/:key/desk/changes` | `{text}` (1..2000) | the desk's state, a new plan round (`factory.md` 5.7) |
| POST `/api/tickets/:key/desk/drop` | `{}` | the desk's state; the ticket is `dropped` |
| POST `/api/tickets/:key/desk/start` | `{}` | the queue (below) with this ticket in it as it is now (`factory.md` 12.6); 400 not ready, 404, 409 when it is not in `todo`, its project is off, its text came from outside, a plan waits or it is being worked on. The owner's token only |
| GET `/api/desk/queue` | | `{paused, why, items: [{key, title, state: "queued"\|"started"\|"held", position, reason, at, notBefore, tries}], goes: [{key, at}], unsaved: string \| null}`: what waits for its plan or for a free run (`factory.md` 12.4) |
| POST `/api/desk/pause`, `/api/desk/resume` | `{}` | the queue; the kill switch pauses it too, and only resume goes on (`factory.md` 12.6). The owner's token only |
| POST `/api/tickets/:key/desk/build` | `{build: "single" \| "team"}` | the desk's state with `ticketBuild`: who builds this ticket (`factory.md` section 10.6); 400 for another value. The owner's token only |
| GET `/api/self-queue` | | the self queue (`factory.md` section 10.9): `{enabled, day, at, plansPerWeekend, buildsPerDay, nextRun, lastWeekend, lastResult, buildsToday, building, held, running}` |
| GET `/api/review` | | the session review (`factory.md` section 9): `{enabled, sessionsPerDay, today, running, last, findings}` |
| POST `/api/review/start` | `{sessions?: [id], force?: bool}` (absent: today's sessions) | at once `{started: true, sessions: N}`: the review goes on in the daemon and the page reads `GET /api/review` (its `running` and `last`); 409 while a review goes on or when `review.enabled` is off |
| POST `/api/review/findings/:id/accept` | `{}` | `{finding, ticket}`: one `self` ticket in `backlog` with label `from-review`; 409 when the finding is decided; the store's 400 `not_ready` |
| POST `/api/review/findings/:id/drop` | `{}` | the finding, `dropped` |
| POST `/api/review/findings/:id/join` | `{key}` | the finding, `joined`; a note on the ticket; 404 for a key that does not exist |
| GET `/api/changes/:id/diff` | | `{id, path, after: "stored" \| "now", before, afterText, diff: Diff}`; 404; 409 when the change is no file edit or its copy is gone |
| POST `/api/diff` | `{project, from, to?}` | `{project, from, to, diff: Diff}`; 400 for a project that is not in the projects list or a ref that is refused; 409 for a folder that is not a git repository |
| GET `/api/sessions/:id/subagents` | | `{children: [ChildView]}` with `lastAction`, `files`, `steering` |
| GET `/api/sessions/:id/subagents/:child` | | `{child: ChildView, job, todo: [TodoItem], transcript: [{role, kind, text, status?}]}`; 404 for a child of another session |
| POST `/api/agents/:id/message` | `{text, interrupt?}` | `202 {id, state}`; 404 not a subagent; 409 it ended or has not started; 400 an empty or too long text |

`Diff` is `{files: [{path, oldPath, status, binary, tooLarge, added, removed, hunks: [{oldStart, oldLines, newStart, newLines, header,
lines: [{kind, old, new, text, ranges?}]}]}], added, removed, truncated}` (`diff.md` section 1). `ChildView` gains `lastAction`
(`{tool, summary, status, at}`), `files` (`[{path, changed}]`) and `steering` (`[{id, text, interrupt, state, at, deliveredAt}]`),
each left out when empty.

```json
{"type":"ticketChanged","key":"KA-12","project":"/home/me/code/kagent","removed":false}
```

`ticketChanged` goes out after every create, change and delete, also one by the `tickets` tool; a window reads `GET /api/tickets`
again. `subagentUpdated` is also sent for the progress of a running subagent (its last action, its files, the receipts of the owner's
messages) with an unchanged `status`; the start of a call at most every 500 ms per child.

## 13. Workflow runs (v0.0.3)

Spec: `workflows.md`. Same transport, auth and error shape as section 3 (400 `invalid_input`, 404 `not_found`, 409 `conflict`). Worker text
passes the daemon's redactor before it leaves (`token-guard.md`).

| Method path | Request | Response |
|---|---|---|
| GET `/api/workflows` | | `{workflows: [{name, description, shipped, steps: [Step], schedule}], invalid: [{file, reason}], workers: {subagent: [name], coder: [{name, mode}]}}`: the shipped ones and the valid files of `<config>/workflows`; a Step has every field of the file (`for_each`, `parallel`, `on_changes`, `do` ...); `workers` is what the form chooses from (workflows.md section 12) |
| GET `/api/workflows/:name` | | `{name, shipped, definition: {name, description, steps}, yaml, schedule}`; 404 for an unknown name (with the reason when the file is not valid) |
| POST `/api/workflows` | `{definition}` | `201` `{name, ...}`: an own definition; 400 with the validator's sentence; 409 for a name that is shipped or taken |
| PUT `/api/workflows/:name` | `{definition}` | `{name, ...}`; 400 for an invalid one and for another name; 404; 409 for a shipped one |
| POST `/api/workflows/:name/duplicate` | `{name?}` | `201` the copy (own); without a name `<name>-copy`, `-copy-2` ...; 409 for a taken name |
| DELETE `/api/workflows/:name` | | `204`; the file (valid or not), its schedule and its canvas layout; 409 for a shipped one |
| GET, PUT `/api/workflows/:name/layout` | PUT `{version: 1, nodes: {id: {x, y}}}` | the layout (`flow-canvas.md` section 10; also of a shipped one; an empty `nodes` when none is kept); 400 for a bad name, an unknown field, over 200 nodes, a bad id or number; 404 for no such workflow |
| GET, PUT `/api/flows/map/layout` | the same | the same for the Map |
| GET, PUT, DELETE `/api/workflows/:name/schedule` | PUT `{schedule, goal, project, enabled?, policy?}` | `{schedule: null \| {id, enabled, scheduleText, goal, project, nextRun, problem, policy, decisions, runs: [{at, status, result, runId, runState}]}}`; PUT `201` the first time; 400 for no time, a time that does not parse, a goal over 8000, a folder that is not one or a definition that is not usable; DELETE `204`, 404 without one |
| GET `/api/runs` | query `project` | `{runs: [{id, title, workflow, project, state, reason, done, total, needsOwner, waiting, ticket, originSession, createdAt, updatedAt}]}` (`originSession`: the conversation the run was started from, or `null`, `flows.md` section 1.5; `waiting`: a task waits at a budget or a stall, H4; `needsOwner` is then true too) |
| POST `/api/runs` | `{workflow, project, goal, ticket?, models?: {role: ref}, session?}` | `201` the Run; 400 for a goal that is empty or over 8000 characters, a folder that is not one (or is KAgent's own), an unknown workflow, a definition that is not valid, a model for a role the workflow lacks; 409 when `workflows.maxRuns` runs are active |
| GET `/api/runs/:id` | | the Run (the definition as it was at the start, the tasks with rounds, workers and progress, the questions and messages); 404. H3: the state `awaiting_checks` with `pendingChecks` (`{name, argv, cwd, timeout, env, required, hash, files}`), on each round `checks` (`{name, argv, cwd, required, outcome, exitCode, signal, seconds, commit, dirty, head, tail, bytes, truncated, scriptsChanged, reason}`; `head` and `tail` were printed by the project's code), on each attempt `checks` (`{round, name, outcome}`), on each stack entry `engineChecks` (`workflows.md` section 16). H4: `raised` (`{run, tasks}` limits the owner raised), `over` (`[{task, scope, unit, used, limit}]`: limits an answer or a stream passed), a computed `budget` (`{run: {limits, used}, tasks: {id: {limits, used}}, stall}` or `null`), on a parked task `park.hold` (`{kind: budget \| stall, scope, unit, used, limit, over}`) and `models` (`workflows.md` section 17). H6: on each task `class` (`routine`/`hard`), `classNote`, `classBy`, `classFixed` and `assigned` (`{worker, model, byClass}`), on the run `hasClasses`, on an implementer step `hard` (`{worker, model?}`) (`workflows.md` section 19). H7: `conflicts` (`{pairs: [{a, b, bKind: task \| project, aSha, bSha, outcome: clean \| conflicts \| notChecked, files, fileCount, why}], note, checkedAt}`; left out until the check ran; `files` are escaped paths from the repository, text only) (`workflows.md` section 20). H1/H2: `usage` and `plannerUsage` (`{requests, inputTokens, outputTokens, cost, seconds, unreportedRequests, unpricedRequests, refused}`, a number or `null` = not reported), on each task `usage`, `attempts` (`{n, startedAt, endedAt, worker, model, auto, outcome, transient, reason, usage}`) and `autoRetries`, on each worker `usage`, `attempt`, `model` (`workflows.md` sections 14 and 15) |
| POST `/api/runs/:id/stop` | | the Run, `stopped`; 409 when it ended |
| POST `/api/runs/:id/pause` | | the Run, `paused`; 409 unless it is planning or working |
| POST `/api/runs/:id/continue` | | the Run; 409 unless it is paused or parked (a parked run: every parked task goes on now) |
| POST `/api/runs/:id/plan` | `{action: "approve", tasks?: [{id, title?, class?, assignee?}]}` or `{action: "reject", reason}` | the Run; `tasks` is the plan after the owner's edits (a task left out is removed); 409 unless it awaits approval, and for a team while the gate has a problem (`workflows.md` 26.3); 400 for a reason that is empty, a removed task another depends on, or an `assignee` that is not a member |
| POST `/api/runs/:id/tasks/:task/decision` | `{choice: "more_round" \| "accept" \| "drop"}` | the Run; 409 unless the task needs the owner (or is parked, `drop` only) and the run works or is parked; `accept` is also 409 the first time when a protected path is changed or cannot be checked: the message names the paths, the same call again accepts them (`workflows.md` section 31.3) |
| POST `/api/runs/:id/tasks/:task/comments` | `{comments: [{path, line, side: "new" \| "old", text}]}` (1 to 20; `diff.md` section 9; owner only, no agent route) | `202 {via: "steering" \| "mailbox", id, state, comments}`: one note with the owner's words by file and line, to the task's running implementer or to its mailbox; 400 for a bad comment or a note over 1500 characters, 404 unknown run or task, 409 when the mailbox is full |
| POST `/api/runs/:id/rerun` | | `201` the new Run: started from the pins of this one (`workflows.md` section 28): its recorded workflow, goal and project, its recorded profiles and models; nothing of its approvals, plan, ticket or schedule; 400 with the first thing that is missing (no pins, a folder, a profile or a model that is gone, a record that does not match its hash), 404 unknown run; owner token only (no tool, no agent route, not in MCP) |
| GET `/api/runs/:id/pins` | | `{pins, definition}`: the recorded profiles with their prompts, through the redactor; 404 for a run without pins; owner token only. The Run's own JSON carries `pins` without the prompts and `rerun {ok, pinned, why?}` |
| POST `/api/runs/:id/tasks/:task/continue` | | the Run; one parked task goes on now; 409 when it is not parked (W5) |
| POST `/api/runs/:id/tasks/:task/budget` | `{scope: "task" \| "run", requests?, tokens?, minutes?}` | the Run; Raise (H4, `workflows.md` section 17.6): the new absolute limits for the task or the whole run are stored on the run (`raised`, never in the definition); each must be above what is used and above the limit now (400), at least one unit; the task must be parked at a budget (409) and `scope` must be the hold's (409); the tasks parked at that scope go on, the same worker told "The owner raised your budget"; owner token only (no tool, no agent route, not in MCP) |
| POST `/api/runs/:id/tasks/:task/model` | `{model, requests?, tokens?, minutes?}` | the Run; Continue with another model (H4, section 17.6): the open attempt ends `budget` and attempt n+1 opens with `model` (`Task.models` holds it for the role); `model` must be a ref the providers can answer with (400); a coder step has none (409); the reviewer may not become the implementer's model (409); a hold of a task budget needs the raise with it (409), a hold of the run needs the run's raise first (409), a stall needs none; owner token only |
| POST `/api/runs/:id/tasks/:task/findings/:finding/reopen` | - | the Run; the owner reopens a declined finding (`workflows.md` section 27.6): it counts as open again, a task that needs the owner gets one more round with it; 404 for an unknown finding, 409 unless it is declined, the run works or is parked and the task needs the owner or is in its loop; owner token only (no tool, no agent route, not in MCP) |
| POST `/api/runs/:id/tasks/:task/assign` | `{member}` | the Run; Reassign (`workflows.md` section 26.6): a task of a team that is `waiting`, `parked`, `needs_owner` or `failed` gets another member of the roster, which must be ready; the task keeps its rounds, attempts, worktree and branch; 400 for a name that is not a member, 409 for a run or task in another state, the same member or one that is not ready; owner token only (no tool, no agent route, not in MCP) |
| POST `/api/runs/:id/tasks/:task/retry` | | the Run; the owner starts a `failed` task again: a new attempt in the stage it failed in, its `blocked` dependents `waiting` again, a `failed` run reopens (`working`); 409 for a task that is not failed, a `paused`, `stopped` or `done` run, or a task with 20 attempts; owner token only (no tool, no agent route, not in MCP) (H2, `workflows.md` section 15.3) |
| POST `/api/runs/:id/checks/approve` | `{hashes}` | the Run; the owner approves the check commands a run in `awaiting_checks` showed (exactly that set, else 409 "the commands changed: read the card again"); the run then starts (`planning` or `working`); 409 when it does not wait; owner token only (no tool, no agent route, not in MCP) (H3, `workflows.md` section 16.3) |
| POST `/api/runs/:id/pushes/:task` | `{fingerprint, approve}` | the Run; the owner answers the push card of one task (A-push, `workflows.md` section 30.8): with `approve: true` and the current fingerprint KAgent pushes the task's branch; 409 "the push changed since you were asked" (the entry has the new facts), 409 when pushing is off or the entry does not ask; `approve: false` denies it; owner token only (no tool, no agent route, not in MCP) |
| POST `/api/runs/:id/pulls/:task` | `{fingerprint, approve}` | the Run; the owner answers the pull request card of a pushed task (section 30.9); without a forge 409 "no forge is set up: open it yourself" with the command; owner token only |
| POST `/api/runs/:id/pushes/:task/reopen` | none | the Run; the owner reopens a failed push card older than 24 hours (section 30.8): it guards KAgent's window again and its Push is live; 409 when the entry is not failed; owner token only |
| GET `/api/scorecard` | query `workflow`, `days` (1 to 3650), `byClass=1` | `{minSamples, rows, since, dropped, groups: [{role, worker, model, class, tasks, tooFew, ...counts}], workflows}`; sums and counts only (H5, `workflows.md` section 18.5); 400 for a bad `days`; owner token only |
| POST `/api/scorecard/reset` | `{confirm: true}` | `{ok, removed}`; 400 without the confirm; owner token only (no tool, no agent route, not in MCP) |
| GET `/api/checks/approvals` | | `{approvals: [{id, project, hash, name, argv, cwd, timeout, env, files: [{path, sha256}], approvedAt, terms, legacy}]}`, newest first (H3; `hash`, `terms` and `legacy` H9) |
| DELETE `/api/checks/approvals/:id` | | 204; the approval is revoked (a run that is going fails its task at the next check); 404 when unknown (H3) |
| GET `/api/checks/sandbox` | | `{state: {available, tool, version, scope, reason}, projects: [{project, mode, grants, network, workerNetwork, coderSandbox, setAt, set, legacy}], deny: [paths], home, limits: {memoryMb, tasksMax, tmpMb}, protects, notProtected}` (H9, `workflows.md` 23.8) |
| PUT `/api/checks/sandbox` | `{project, mode: "sandboxed" \| "unsandboxed", grants?: [folders, "~/" allowed], network?: [command hashes], workerNetwork?: bool, coderSandbox?: bool}` (the last two: `workflows.md` 29.3) | the project's row; 400 naming the grant and the rule (deny list, the project, not a folder); the project's commands ask for approval again (H9) |
| POST `/api/runs/:id/protect` | `{patterns}` (1 to 50) | the Run; the owner protects more paths of a run that has not ended (`workflows.md` section 31): added to `protected` (`[{pattern, by: "definition" \| "owner", at}]`, also in the Run's JSON) and enforced at once; 400 with the problem of a pattern or over 100 on the run, 404 unknown run, 409 when the run ended or a task's folder cannot be read (nothing is added then); there is no way to remove one; owner token only (no tool, no agent route, not in MCP) |
| POST `/api/runs/:id/export` | | `200` `{path, files, bytes}`: the run written as `~/Documents/KAgent/runs/<id>-<date>.tar.gz`, what looks like a secret removed (`workflows.md` section 33); any state, one that has not ended is marked partial; 404 unknown run, 500 when the file cannot be written; owner token only (no tool, no agent route, not in MCP); a paired phone needs a Step-up |
| POST `/api/runs/:id/worktrees/cleanup` | | `{removed: [{task, path}], kept: [{task, path, why}]}`: the worktrees of finished tasks that hold nothing that would be lost (clean tree, HEAD on its branch, not locked; never forced; the branch stays) (W5) |
| POST `/api/runs/:id/questions/:qid/answer` | `{text}` | the Run; 409 when answered already |
| GET `/api/runs/:id/tasks/:task/diff` | | `{project, from: "HEAD", files, diff: Diff}`: the working tree against the last commit, only the files the task's worker changed; for a task with its own worktree, everything it did against its base (`from` is the base commit); 409 for a folder that is not a git repository |

W5 adds to the Run: `parkedUntil`, `base {branch, sha, dirty}`, `stack` (`[{order, task, title, state, branch, baseBranch, baseSha, baseKind, commits, commitCount, worktree, worktreeState, verified, notVerified, alsoDepends}]`; worker text), states `parked`; to a task `park {reason, until, since, stage, auto}`, `parks`, `worktree {n, path, branch, baseBranch, baseSha, baseKind, alsoDepends}`.

Event (`/ws`): `{"type":"runUpdated","runId":"run_1a2b3c4d","project":"/home/me/code/kagent","state":"working","done":1,"total":3}` after every
change of a run or one of its tasks (a worker's start or end, a round, a question, an owner's action); a window reads the run again.
`state` is `planning`, `awaiting_approval`, `working`, `paused`, `done`, `stopped` or `failed`. The workers are subagents of the run's own
session (origin `run`, hidden from the session list): `subagentUpdated` with that session id carries their progress, and
`GET /api/sessions/:runSession/subagents[/:child]` and `POST /api/agents/:id/message` (section 12) steer them.

### Graph flows (F3a, `flows.md` section 2)

Owner token only: no `/api/agent/*` route and no MCP tool; one chat tool starts a flow, `flow_run` (`flows.md` section 3.4). A phone: the GETs and the check pass, the rest needs the Step-up.

| Method path | Request | Response |
|---|---|---|
| GET `/api/flows` | | `{flows: [{name, description, nodes, edges, budget}], invalid: [{file, reason}]}`: the files of `<config>/flows` |
| POST `/api/flows` | `{definition: {name, description, budget?, nodes, edges}}` | `201` `{name, definition, yaml}`; 400 with the one sentence of `flows.md` section 2.3; 409 for the name of a flow or a workflow |
| GET `/api/flows/:name` | | `{name, definition, yaml}`; 404 (with the reason when the file is not valid) |
| PUT `/api/flows/:name` | `{definition}` | `{name, definition, yaml}`; 400 for an invalid one and for another name; 404 |
| DELETE `/api/flows/:name` | | `204`; the file, valid or not |
| POST `/api/flows/:name/check` | `{definition}` | `{ok: true}` or `{ok: false, problem}`; nothing is written |
| POST `/api/flows/:name/run` | `{project, goal, session?}` | `201` the Run; refused as `POST /api/runs`, and 409 for the 21st start of the flow by hand in an hour |
| GET, PUT `/api/flows/:name/layout` | PUT `{version: 1, nodes: {id: {x, y}}}` | the places of the boxes, as `/api/workflows/:name/layout`; 404 for a flow that is not there or not valid; a phone's PUT needs the Step-up |
| GET, PUT, DELETE `/api/flows/:name/schedule` | PUT `{schedule, goal, project, enabled?, policy?}` | as `/api/workflows/:name/schedule`; 400 when the start node does not allow `schedule` (`flows.md` section 3.2) |
| GET `/api/flows/node-kinds` | | `{kinds: [{kind, fields, outcomes, gives}], tools: [{name, description, schema}], limits}` for an editor (`flows.md` section 3.9) |
| POST `/api/runs/:id/nodes/:node/answer` | `{button, since}` (`since` of the `ask` it answers) | the Run: the owner's answer to a node that waits; 400 for a button it does not have, 404, 409 when it does not wait, asks another question by now (`since` is not that of its `ask`) or the run is paused |

A flow run is a Run with `flow: {attended, definition, current, nodes: [{id, state, rounds, startedAt, endedAt, outcome, output: {ok, text, fields}, error, ask: {kind,
text, buttons, since}, run, ownerThere, items}], edges: [{from, to, on, rounds}]}` (`flows.md` section 2.8); `output` is text of workers and commands. A run a flow started has
`parentRun`, `parentNode` and `cap` (the limits the flow had left). A row of `GET /api/runs` has `kind` (`flow` or `workflow`), `parentRun` and `parentNode`. For a flow run the routes of a task's
decision, Retry, assign and findings, `protect` and `rerun` answer 409.

### Comparisons (H10, `workflows.md` section 22)

One task tried by 2 to 4 workers, reviewed blind, shown side by side. Owner token only: no `/api/agent/*` route, no tool, no MCP tool, no schedule
(tests per surface in `agent_api/tests_workflows.rs`). Worker text passes the redactor as everywhere in this section.

| Method path | Request | Response |
|---|---|---|
| POST `/api/compare/estimate` | `{workflow, workers}` | the expected cost per candidate from recorded runs and prices, `unknown` with a reason where either is missing (workflows.md section 22.5a); owner only, nothing is made |
| POST `/api/compare` | `{workflow, project, goal, budget: {requests?, tokens?, minutes?}, workers: [{kind: "subagent"\|"coder", profile, model?}]}` | `201` the comparison (as `GET`, no mapping). 400 for: a workflow with a planner or without an implementer and a reviewer, not 2 to 4 workers, the same worker twice, no limit in any unit, a worker the project's rule refuses (`workers[i] (...): <the rule's sentence>`), a project that is not a git repository; 409 while another comparison of the project is `awaiting_checks` or `running`, and for unapproved check commands on an unattended start. Nothing exists after a refusal |
| GET `/api/compare` | query `project` | `{comparisons: [{id, title, project, workflow, state, kept, candidates: [{label, state, run}], createdAt}]}`, newest first; no worker, no model |
| GET `/api/compare/:id` | query `reveal=1` | `{id, project, workflow, title, goal, state: "awaiting_checks"\|"running"\|"done"\|"stopped", reason, base: {branch, sha, dirty}, budget, kept, halted, pendingChecks, candidates: [{label, state: "queued"\|"started"\|"stopped"\|"failed", reason, run, runState, taskState, done, accepted, rounds, verdict, findings, checks, branch, lines: {files, added, removed}\|null, usage, taskUsage, parks: {limit, budget, stall}, waiting, error, worker?}], createdAt}`. `worker` (the mapping label to worker) only with `reveal=1`. `usage` is what the candidate's implementers used, `taskUsage` every worker of the task; `null` is "not reported", never 0. 404 |
| POST `/api/compare/:id/stop` | | the comparison; every candidate run is stopped, a queued one is `stopped` without a run; 409 when it ended |
| POST `/api/compare/:id/continue` | | the comparison; after a restart the paused candidates go on and the queue starts; 409 when it ended |
| POST `/api/compare/:id/checks/approve` | `{hashes}` | the comparison; exactly the commands the card listed (else 409), then the candidates start |
| POST `/api/compare/:id/keep` | `{label}` or `{label: null}` | the comparison; a label and nothing else (no ref, worktree or file changes); 400 for a label with no run |
| POST `/api/compare/:id/cleanup` | | `{removed: [{label, task, path}], kept: [{label, task, path, why}]}`: the worktrees of the candidates that are not the kept one (all, when none is kept) by the rules of `workflows.md` section 13.7; no branch is deleted |

Additions to earlier answers: a row of `GET /api/runs` has `comparison: {id, label}` for a candidate (else `null`); `GET /api/scorecard` takes
`comparison=only|exclude` (default: all) and its rows carry `comparison: true` for a candidate; `workflow_status` names a candidate by its label and the
comparison's id and never shows who made it.

## 14. MCP servers and import (v0.0.3)

Specs: `mcp-client.md`, `import.md`. All under `/api`, bearer token like the rest.

### MCP servers (Settings -> MCP servers)

| Route | Body | Answer |
|---|---|---|
| `GET /api/mcp` | | `{enabled, error, servers: [{name, command, args, env (names), cwd, enabled, state: off\|idle\|starting\|running\|failed, error, tools: [{name, fullName, description, enabled, readOnly, readOnlyHint, destructiveHint, changed, acceptedDescription, refused}], log (last 40 lines)}]}` |
| `POST /api/mcp/servers` | `{name, command, args?, env?: {NAME: value}, cwd?}` | 201 and the view; 400 for a bad name, command, variable name or folder, or a name in use. The values go to `mcp.secret` and are never sent back |
| `PUT /api/mcp/servers/:name` | `{enabled}` | the view |
| `GET /api/code-graph` | | `{enabled, checkout, allowLinks, uv: path \| null, checkoutError, projects: [{folder, state: indexed\|running\|not approved\|declined\|link outside\|refused\|failed, note}]}` (`mcp-client.md` section 10.7); the setting is saved with `PUT /api/settings` `{codeGraph: {...}}` |
| `DELETE /api/mcp/servers/:name` | | 204; the process ends, the values and the log go |
| `POST /api/mcp/servers/:name/restart` | | `{ok, error, view}`: the count of restarts is cleared |
| `PUT /api/mcp/servers/:name/tools/:tool` | `{enabled?, readOnly?}` | the view; `enabled: true` accepts the description as listed now; 400 for a tool that is not listed or whose name is refused |

Servers at an address (`mcp-client.md` section 8), owner token only (an agent token is 403 here as on every `/api` route but
`/api/agent/*`). `GET /api/mcp` servers also have `type: "stdio"|"http"`, `url`, `headers` (names), `local`; `command` is empty for `http`.

| Route | Body | Answer |
|---|---|---|
| `POST /api/mcp/servers` | `{name, type?: "http", url, headers?: {Name: value}, local?}` (or the stdio body) | 201 and the view; 400 with the sentence for a bad URL, header, query secret, or a local address without `local` |
| `POST /api/mcp/test` | an add body, or `{name}` of a saved server | `{ok, error, transport: "streamable-http"\|"sse", serverName, serverVersion, tools: n}`; connects, saves and switches nothing; never at the load of the page |
| `POST /api/mcp/paste` | `{text, confirm?: bool, rename?: {from: to}}` | without `confirm`: `{ok, servers: [{name, suggestedName, kind, url, command, args, headers (names), env (names), placeholders, ignored, problems}], problems}`; with it: adds every server (values to `mcp.secret`) and answers the view; 400 while a problem or a placeholder is left |
| `GET /api/import/mcp` | | `{files: [{agent, path, entries, error}], programs: n, entries: [{key, agent, where, original, name, suggestedName, url (no user part, query values dropped), headers (names), placeholders: [{header, vars}], local, needsLocal, ignored, problems}]}`; reads the other agent's files, connects to nothing, shows no value (`import.md` section 8) |
| `POST /api/import/mcp` | `{key, name?, local?, values?: {Header: value}, confirm?: bool}` | without `confirm`: the checked entry as above plus `ok`; with it: adds that one server (values copied from the file to `mcp.secret`, every tool off) and answers `{added, view}`; 400 while a problem or a placeholder is left; 404 for a key the file no longer has |
| `GET /api/mcp` per server at an address | | also `changeStream: "connecting"\|"open"\|"none"\|"ended"` and `changeStreamNote` (`mcp-client.md` section 8.7); `null` for a program |
| `POST /api/mcp/servers/:name/tools` | `{enable?: "all"\|"read-only-hinted"\|[tool], disable?: [tool], dryRun?}` | `{changed: [{name, description (first line), readOnlyHint}], view}`; marks nothing read-only; `dryRun` changes nothing |
| `GET /api/mcp` per server at an address | | also `auth: "oauth"\|"headers"` and `oauth`: `null`, or `{state: "signed-in"\|"sign-in"\|"waiting", until, renews, again, authOrigin, scopes, endsAt}` for a server signed in to or one that asks for it; the server `state` may be `sign-in` (`error` is then its sentence). Never a token, never the browser's address (`mcp-client.md` section 9) |
| `POST /api/mcp/servers` | the address body with `auth: "oauth"` | an entry that is signed in to: no `Authorization` header allowed; the owner signs in after saving |
| `POST /api/mcp/servers/:name/oauth/start` | `{approve?: {origins: [origin], local?}}` | one of `{step: "confirm", sentence, mcpOrigin, origins, authOrigin, tokenOrigin, scopes, localHosts}` (nothing is asked of another origin before the yes), `{step: "client", redirect, authOrigin}` (register by hand), `{step: "browser", url, endsAt}` (the page opens `url`; the one-time listener waits until `endsAt`); 400 with the sentence for every refusal of discovery (`mcp-client.md` section 9.4) |
| `POST /api/mcp/servers/:name/oauth/client` | `{clientId, clientSecret?}` | `{ok}`; only after a `client` step (the redirect shown is kept with the client) |
| `POST /api/mcp/servers/:name/oauth/wait` | `{seconds?}` (at most 100, default 30) | `{state: "waiting"\|"signed-in"\|"failed"\|"cancelled"\|"timed-out"\|"none", error}` |
| `POST /api/mcp/servers/:name/oauth/cancel` | | `{cancelled}`: the listener closes at once |
| `POST /api/mcp/servers/:name/oauth/logout` | | the view; the refresh token is revoked when the metadata names where, the tokens and a registered client are deleted |

The master switch is `PUT /api/settings {"mcp": {"enabled": bool}}`. Events: a `notice` with key `mcp:<server>:failed` when a server
is cut off or waits for a sign-in ("MCP server <name>: sign in again. Sign in on the MCP servers page"), and `mcp:<server>:<tool>` when a
tool's description changed (the tool is then off). The one-time listener of a sign-in is on `127.0.0.1`, a random port, not under `/api`.

### Import (Settings -> Import)

| Route | Body | Answer |
|---|---|---|
| `GET /api/import/scan` | | `{sources: [{source: claude\|zcode\|copilot, label, found, error, sessions, bytes, first, last, projects: [{key, folder, exact, sessions, bytes, first, last, isProject}]}]}`: counted from file names and one query, no session read |
| `POST /api/import/jobs` | `{source, since?: "7d"\|"30d"\|"8w"\|"all", projects?: [key], dryRun?, createProjects?}` | 202 `{id}`; 409 while a job runs; 400 for another source or period |
| `GET /api/import/jobs/:id` | | `{id, dryRun, source, state: running\|done\|failed, done, total, filtered, results: [{source, sourceId, title, folder, status: imported\|updated\|skipped\|failed, reason, messages, badLines, cutMessages, sessionId, project}], error}`; sessions a filter left out are counted in `filtered`, not listed |
| `GET /api/import/commands` | | `{files: [{path, entries, error}], commands: [{key, name, agent, where, description, exists, problems, runs: [text], refs: [text], args: "none"\|"mapped"\|"positional", ignored: [{key, value}]}]}`; reads files, writes nothing (`import.md` section 9) |
| `POST /api/import/commands` | `{keys: [text]}` | `{imported: [name], skipped: [{name, reason}], disabled: [name]}`: each is a skill that is off until the owner switches it on |
| `GET /api/import/instructions` | | `{files: [{key, agent, agentId, kind, path, project: text\|null, size, hash, state: new\|same\|changed, importedAs: {name, on}\|null, refusal: text\|null, importable, lines?, preview?: [text], refs?: [text], ignored?: [{key, value}], appliesTo?: text\|null, cut?, secrets?, hidden?}], notes: [{path, reason}], waiting, maxWaiting}`: `project` is null for a file of the user, `refusal` the reason a file cannot be imported (then `lines` to `hidden` are left out), `importable` false for a refused or `same` file, `notes` the files that were not offered (at most 100, then one "N more" line), `waiting` the imported files that wait for review and `maxWaiting` (50) the most that may; reads files, writes nothing (`import.md` section 10) |
| `POST /api/import/instructions` | `{files: [{key, hash}]}` (1 to 20, unknown fields 400) | `{imported: [{name, path}], skipped: [{path, reason}]}`: each a memory held for the owner's review (`memory.md` section 11.1) |

A job is one task of the daemon; the last six are kept in memory. A real job sends `sessionMetaChanged` for each conversation it
made or updated. The session meta of an imported conversation has `imported: {source, sourceId, label, messages, importedAt}`.


## 14. Routes, credentials and the usage report (v0.0.3)

Specs: `routes.md`, `usage.md` section 13. Same transport, auth and error shape as section 3.

| Route | Body | Answer |
|---|---|---|
| `GET /api/routes` | | `{routes: [{name, ref, job: chat\|vision, entries: [{model, credential: string\|null, providerName, modelName, state: ready\|switched off\|no key\|out\|cooling\|kept for you, why, until: string\|null}]}]}`: the routes with each entry's state now |
| `GET /api/routes/log?session=&turn=` | | `{records: [{at, sessionId, turnId, kind: walk\|chose\|failed\|answered, model, why}]}`: the steps of walks, oldest first, the last 500 since the daemon started; no prompt, answer or key |
| `GET /api/providers/:id/credentials` | | `{credentials: [{name, hasKey}]}`; 404 for an unknown provider |
| `POST /api/providers/:id/credentials` | `{name, apiKey}` | the list as above; 400 for a bad or held name (1 to 32 of `A-Za-z0-9._-`), an empty key, more than 8 credentials |
| `DELETE /api/providers/:id/credentials/:name` | | the list; 404 for no such credential; 409 while a route names it (the message lists the routes) |
| `GET /api/usage/report?from=YYYY-MM-DD&to=YYYY-MM-DD` | | `{from, to, rows: [{day, provider, providerName, model, source: chat\|voice\|subagent\|task\|other, requests, inputTokens, outputTokens, costUsd: number\|null}]}`; 400 for a bad day, `from` after `to`, or more than 366 days |

No answer carries a key, not even masked. Changes to earlier answers (additions only):

- `GET /api/providers` rows gain `credentials: [{name, hasKey}]`.
- `GET /api/models` gains `routes` (`chooser.md` section 7).
- `GET /api/usage` has one more row for each named credential that was used or has a limit: `{id: "<provider>#<name>", name: "<Provider> (<name>)",
  account: true, ...}` after its provider's row (`usage.md` section 11); every row has `account`.
- Routes are written with `PUT /api/settings {"routing": {"routes": {"<name>": {"job", "entries": [{"model", "credential"?}]}}}}`; `null` for a
  name removes the route. The patch is refused (400) for a model that is unknown, not a chat model (a `vision` route: not reading images), a credential
  that does not exist, a route that a model setting still names, or a model setting (`chatModel`, `fallbackModel`, `fastModel`, `visionModel`) that names a route
  that does not exist or has the other job; `liveModel` cannot be a route.
- `PUT /api/settings {"usage": {"reservePct": 0..50}}`: the reserve for unattended work (`usage.md` section 12).

## 15. The task file and recordings (v0.0.3)

- `GET /api/sessions/:id/task`: `{text, goal, updatedAt}`; the text is empty without a file; 404 for an unknown session.
- Event `taskUpdated {sessionId, text}` (empty text: the file was removed).
- `GET /api/sessions/:id/context` (`context.md` section 2): `ContextUsage {sessionId, model, window, compactAt, used, measured,
  parts: [{id, label, chars, tokens}], tools, messages, last: {input, cached, output, reasoning} | null, total: {requests, input,
  cached, output, reasoning, costUsd}, at}`. The last answered request of a turn, or (after a restart, a compaction, or a session
  that never ran) an estimate of the next one (`measured: false`, `last: null`); 404 for an unknown session.
  With `?detail=1` also `groups: [{part, items}]` and `notSent: {tools, skillsByName, shortened}` (`context.md` section 8); the
  event never carries them.
- `GET /api/sessions/:id/context/off` (`context.md` section 10): `{toolGroups, mcpServers, tools, skills, memories}`, what the conversation
  leaves out (all five lists, empty when nothing is). `PUT` takes the same object as the whole new value (a list left out of the body is
  empty, another key is refused) and answers as `GET`. 400 `invalid_input` for an unknown name or one the loop needs, 404, 409 while a
  turn of the conversation runs. Owner's token only; a phone needs a Step-up for `PUT`. `sessionMetaChanged` on a change.
- Event `contextUsage {sessionId, usage}`: the same view, completed with the answer, sent after every answered model request of a
  turn. A summary, a title and the live voice model never send one.
- `POST /api/sessions/:id/side {question, accept?}` (`side-question.md` section 4): a question beside the conversation, `202 {sideId, model, waits}`;
  409 `conflict` with the reason, 409 `cost` with `{estimateMicro, currency, tokens}` for one the owner must say yes to first (`accept`: that
  price). `DELETE /api/sessions/:id/side/:sideId` stops it: 204, or 404 when it is over.
- Event `sideAnswer {sessionId, sideId, state, text, error?, cost?}`: the whole answer so far; `state` is `writing`, `done`, `stopped` or `failed`.
- `PUT /api/sessions/:id/recording {on}`: the meta; `GET /api/sessions/:id/recording[?confirm=owner-text]`: the redacted recording
  (`kagent-recording`, version 1); without `confirm` the owner's own words read `[owner text withheld]`; 404 while nothing was recorded.
- `kagentd replay <file>` prints what the loop does with a recording.
## 15. Health check (v0.0.3)

Spec: `health.md`. The Health check tab of System.

| Method and path | What |
|---|---|
| `GET /api/health` | `{report, scanning}`: the last report of this daemon run (`null` before the first scan) and whether a scan is running |
| `POST /api/health/scan` | scans (one at a time; a second request waits and gets the report of the first) and returns `{report}` |
| `GET /api/health/weekly` | `{weekly, task}`: the keys of `settings.health.weekly` and the built-in task (`id`, `enabled`, `nextRun`, `lastRun`, `lastStatus`, `lastResult`, `running`) (`health.md` section 9.5) |
| `PUT /api/health/weekly` | a patch of the keys of `weekly`; 400 with the daemon's sentence for a value out of its range; answers as `GET` |
| `POST /api/health/weekly/run` | "Run now": 202 `{task}`, 409 while a run goes |
| `POST /api/health/open` | shows System -> Health check in the UI (the button of the weekly notice) |

`report`: `{scannedAt, tookMs, causes: [{id, title, area, count, bytes, confidence, summary, evidence: [{command, count, note}], items, actions}], unavailable: [{area, command, reason}]}`;
an action is `{kind: "no_root", what, reversible}`, `{kind: "owner_command", commands: [{text, root, why}]}` or `{kind: "not_fixable", reason}`.
A fix is not a route: the window calls the tool through `POST /api/ui/tools/health/call` with `{input: {action: "fix", id}}`, so it asks like any call.

### 15.1 Disk (health.md section 7)

| Method and path | What |
|---|---|
| `GET /api/disk` | `{home, filesystems, unavailable, scan}`: the disk file systems (`{source, fstype, mount, size, used, avail, usedPct}`; one `df`), the reason when `df` is missing, and the scan's state |
| `GET /api/disk/scan` | the state alone, cheap enough to poll every second: `{phase: idle \| running \| done \| failed, root, entries, bytes, current, error, result}` |
| `POST /api/disk/scan` | `{path?, depth?}` (a folder under the home, default the home; depth 1 to 4, default 3): starts the scan on a niced thread and answers 202 `{started, root}` at once; 409 while one runs, 400 for a path outside the home |
| `DELETE /api/disk/scan` | cancels a running scan; the partial result is kept (`partial: true`) |
| `POST /api/disk/open` | `{path}`: opens the folder (the file's folder for a file) in the file manager; only under the home |
| `GET /api/disk/model-dupes` | the duplicate model files search (`models-folder.md` section 7.1), cheap enough to poll: `{phase: idle \| running \| done \| failed, totalBytes, doneBytes, filesTotal, filesDone, current, error, result}`; `result` is `{groups, linked, skipped, notes, wastedBytes, files, cancelled}` |
| `POST /api/disk/model-dupes` | no body: starts the read-only search of the models folder on the owner's click, 202 `{started}`; 409 while one runs |
| `DELETE /api/disk/model-dupes` | cancels a running search within one read chunk; what was found is kept (`cancelled: true`) |
| `GET /api/disk/cleanup` | the five cleanup groups of the Disk page (`health.md` section 7.1) from memory, nothing is collected: `{groups: [{id: dev \| docker \| models \| vms \| old, name, blurb, phase: idle \| running \| removing \| done \| failed, error, list}], removing}`; `list` is `null` before the first listing, else `{group, listedAt, tookMs, items: [{id, kind, title, detail, path, bytes, lastUsed, state: safe \| warn \| inUse \| listOnly, warning, how, removable}], totalBytes, removableBytes, shown, found, partial, partialReason, unavailable, ownerCommands: [{text}], note}` |
| `POST /api/disk/cleanup/<group>/list` | `{days?, minMb?}` (`dev` and `old`: age 14 to 3650 and 30 to 3650 days; `old` and `vms`: size 50 to 100 000 MB): starts the collection on the owner's press, 202 `{started}`; 404 for an unknown group; 409 while that group lists or removes; 400 for a number out of range |
| `GET /api/disk/cleanup/<group>` | that group's state alone, cheap enough to poll: `{id, name, blurb, phase, error, list}` |
| `DELETE /api/disk/cleanup/<group>/list` | cancels a running collection; what was found is kept, `partial: true` |
| `POST /api/disk/cleanup/<group>/remove` | `{ids: string[], confirm: {count, bytes}}`: removes the ticked items of the LAST listing (an id not in it is refused); 200 `{results: [{id, ok, error?, trashed}], removed, failed, freedBytes, trashedBytes, before, after, list}` (`freedBytes` is `before - after` of a new listing); 400 `invalid_input` (no ids, more than 200, a duplicate), 400 `list_only` (`vms`), 404, 409 `conflict` (a listing or removal runs, or the confirm does not match the list: "the list changed: look again", nothing happens) |

`result`: `{root, tree, topDirs: [{path, bytes}], topFiles, entries, unreadable, skipped: [{path, reason}], skippedCount, partial, tookMs}`; a tree node is
`{name, path, bytes, files, dir, children}`. No route deletes a file: the cleanup is the health tool's `fix` (an approval each).

## 15.2 Footprint (footprint.md)

| Method and path | What |
|---|---|
| `GET /api/footprint` | `{build, idle, daemon: {cpuSecs, childrenCpuSecs, rssKb, threads, openFiles, uptimeSecs}, window, spawns: {lastMinute, lastHour, total}, budgets, checks: [{name, value, limit, unit, ok}]}`. Not counted as activity by the idle flag |
| `GET /api/footprint/unit` | `{installed, path, wouldAdd, canUpdate, note}`: the limit lines the installed unit lacks |
| `GET /api/footprint/growth` | `{power, stores, sweep, models}`: the power state and what it slows, every store's size and cap, the last sweep, the models KAgent keeps loaded (`footprint.md` section 7.6) |
| `POST /api/footprint/sweep` | the owner's click: one growth sweep now; `{at, trimmed, skipped, errors, stores}`; 409 while one runs |
| `POST /api/footprint/unit` | the owner's click: adds the missing limit lines to the installed unit and runs `daemon-reload`; `{added, status, note}`; 409 under `KAGENT_HOME` |


## 15.3 GPU and memory (resources.md)

Owner only (`/api`): an agent token gets 403, `/api/agent/*` and MCP have no such route, there is no tool for the model.

| Method and path | What |
|---|---|
| `GET /api/resources` | `{gpus: [{index, name, usedMb, totalMb}], memory: {availableMb, swapUsedMb, swapTotalMb}, held: [{id, kind: "ownRouter" \| "router" \| "ollama" \| "helper" \| "daemon", name, state, busy, gpuMb, ramMb, swapMb, freeable, why}], others: {gpuMb, swapMb}}`. A number that cannot be read is null. Loads and wakes nothing |
| `POST /api/resources/free` | `{force?}` (unknown fields refused): unloads what is idle, with `force` also what is busy; `{freed: [{name, gpuMb, ramMb, swapMb}], skipped: [{name, why}], failed: [{name, why}], before, after}`; 409 while a run is under way. Written to the audit log (kind `resources`) |

## 16. The browser extension (v0.0.3)

Spec: `extension.md`. Two sides: the owner's (the window, bearer token) and the extension's (a capture key and its origin).

| Method path | Auth | Request | Response |
|---|---|---|---|
| GET `/api/extension` | token | | `{enabled, keys: [{id, name, extensionId, createdAt, lastUsedAt}], pairing: {expiresAt}\|null, extensionId}`; no code, no key |
| POST `/api/extension/pairing-code` | token | | `{code, expiresAt, ttlSec: 120}`; 429 while pairing is locked |
| DELETE `/api/extension/keys/:id` | token | | `204`; 404 |
| POST `/api/capture/pair` | the code; `Origin: chrome-extension://<id>` | `{code, extensionId, name?}` | `{key, id, name, extensionId}` (the only answer with a key); 403 `wrong_code` / `origin_refused` / `disabled`; 429 after 5 wrong codes (5 minutes); 409 at 10 keys |
| POST `/api/capture` | capture key + `Origin` | `{kind, title, url, selection?, markdown?, blocks?, fragmentUrl?, linkUrl?, imageUrl?, image?: {dataBase64}, note?, project?, labels?, action?, seenBy?, clientId?}` | `201` (a retry with the same `clientId`: `200`) `{id, action, ticket: {key, url}\|null, conversation: {id, url}\|null, memory: {name, url}\|null}`; 400, 409 `confirm_provider` / `refused` / `conflict` (memory full, or 50 captures wait for review: `memory.md` section 11), 413, 422, 429 |
| GET `/api/capture/projects` | capture key + `Origin` or `X-KAgent-Extension` | | `{projects: [name], inbox: "Inbox", brain: {providerId, provider, model, local}\|null}` |
| GET `/api/capture/:id` | capture key + `Origin` or `X-KAgent-Extension` | | `{id, action, createdAt, ticket: {key, url, title, state}\|null, conversation: {id, url}\|null, memory: {name, url}\|null}` (what became of the memory is not said, `extension.md` section 7); 404 for another key's capture |

A capture key answers **401 on every other route**; a wrong or missing `Origin` is 403 `origin_refused` (a GET may carry
`X-KAgent-Extension: <id>` instead of an `Origin`, `extension.md` section 4.1). `OPTIONS` answers the preflight for a paired extension's origin
only (`/pair`: any well-formed extension origin). The capture body limit is 12 MB (the image); 200 KB of text, 20 blocks, 30 captures a minute
per key. Event: `{"type":"extensionChanged"}` after a pairing, a revoke or a change of the switch.


## 17. The time tracker (v0.0.3)

Spec: `time-tracker.md`. Every route needs the API token; a capture key gets 401. No route returns a window title but `today`, which is the owner's own list.

| Method and path | Request | Response |
|---|---|---|
| GET `/api/tracker` | | `{enabled, state, reason, pausedUntil, byHand, support: {reader, note}, currentTicket: {key, since}\|null, question: {id, ticket, text}\|null}`; `state` is `off`, `paused`, `outsideHours`, `locked`, `idle`, `noWindow`, `recording` or `unavailable` (`reason` says why: "not available on this session"); no title, no detail of what is open |
| POST `/api/tracker/pause` | `{minutes?}` (1 to 1440; none: until resumed) | the status |
| POST `/api/tracker/resume` | | the status |
| POST `/api/tracker/record-now` | | the status; records outside the work hours until midnight |
| POST `/api/tracker/forget` | `{minutes}` (5 to 240) | `{deleted, cut}`: the activities that started inside the window go, one that began before it is cut to where it begins |
| DELETE `/api/tracker/activities?confirm=true` | | `{deleted}`; 400 without `confirm=true` |
| DELETE `/api/tracker/activities/:id` | | `{deleted: id}`; 404 |
| GET `/api/tracker/today?date=YYYY-MM-DD` | | `{date, workSeconds, blocks: [{start, end, seconds, kind, project, folder, branch, ticket, source, notWork, projectKey, activities: [{id, start, end, kind, app, title, project, folder, branch, url}]}]}`; times are unix seconds; `source` is `branch`, `title`, `in progress` or `chosen` |
| PUT `/api/tracker/current` | `{ticket: "KA-31"\|null}` | the status; 400 for what is not a key |
| POST `/api/tracker/answer` | `{id, answer: "switch"\|"stay"\|"notwork"}` | `{answered}`; 400 when the question is not open |
| POST `/api/tracker/reminder` | `{rule: "stretch"\|"lunch"\|"eyes"\|"endofday"\|"overtime", answer: "done"\|"snooze"\|"notnow"}` | `{rule, answered}` |
| GET `/api/tracker/ticket/:key?date=` | | `{key, date, seconds, blocks: [{start, end, seconds, project, source}]}`; no title |
| GET `/api/time/evidence?date=` | | `{date, collectors: [{name, reads, on, status, note, at, count, truncated}], blocks: [{start, end, project, folder, ticket, items}], unplaced: [item]}`; `status` is `off`, `ok`, `notAvailable`, `error` or `notRun`; `count` is null unless `ok`; an item is `{id, source, kind, start, end, title, detail, folder}` (time-tracker.md section 11) |
| POST `/api/time/evidence/collect` | `{date?}` | the same body after running the collectors that are on; 400 for a bad date, 409 while the tracker is off or paused |
| DELETE `/api/time/evidence?date=` | | `{date, deleted}` |
| GET `/api/time/day?date=` | | `{date, folder: {set, path}, version, exists, rows, blocks: [{...block, items, roundedSeconds}], unplaced, recordedSeconds, plannedSeconds, loggedInFileSeconds, targetSeconds, slotMin, workDay, trackerOn, logging, dayCapSeconds}`; a row is the day file's row (`start`, `end`, `issue`, `comment`, `estimated`, `evidence`, `worklogId?`, and every field the file has); `version` is `none` when there is no file (K4, `time-tracker.md` section 12) |
| PUT `/api/time/day` | `{date, version, rows}` | the same body after the save; 400 for a bad row (the message names the row), a change of the ticket or the `worklogId` of a logged row, or its removal; 409 `conflict` when the file changed since `version` |
| POST `/api/time/day/{date}/log` | `{action: "log"\|"update"\|"delete", version, site, overCap, seenTotalSeconds, rows: [{index, issue, start, end, comment, worklogId?}]}` | `{results: [{index, state, worklogId?, message?}], day}`; `state` is `logged`, `found`, `updated`, `deleted`, `failed` or `notTried`. The owner's click only: owner token, an `Origin` of KAgent's own page (403 `not_the_window`), `tracker.jira.logging` on (403 `logging_off`); 400 `invalid` or `over_cap`, 409 `busy`, `conflict`, `changed` or `site_changed`. Never on `/api/agent/*`, never a tool (time-tracker.md section 13.3); 502 when Jira cannot be read for the cap |
| POST `/api/time/review/confirm` | `{id, open}` | `{open, seconds}`: the page's confirmation `id` (letters, digits, `-`, at most 64) of the review is open or closed (the desktop tools refuse to click or type while one is, when they cannot tell where the input lands); each id lapses after `seconds` (120) unless said again, and a close removes only its own id. The owner's token and KAgent's own `Origin` (else 403 `not_the_window`); a bad id 400 (time-tracker.md section 13.7.1) |
| GET `/api/time/month?month=YYYY-MM` | | `{month, folder, days: [{date, recordedSeconds, plannedSeconds, loggedInFileSeconds, rows, unloggedRows, workDay}], totals, slotMin, targetSeconds}` |
| GET `/api/time/jira` | | `{backend: {chosen: "mcp"\|"acli"\|"rest"\|null, why, available: {mcp, acli, rest}, setting}, site, kind, address, email, mcpServer, hasCredential, state, lastTest}`; never the credential |
| PUT `/api/time/jira/credential` | `{token}` | the same view; owner token only (never on `/api/agent/*`); kept in the keyring slot `jira` with the origin of the address now set |
| DELETE `/api/time/jira/credential` | | the same view |
| POST `/api/time/jira/test` | | `{ok, me?, backend?, state, message, at}`: who am I, and nothing else |
| GET `/api/time/jira/issue?key=` | | `{key, title, status}` |
| GET `/api/time/jira/search?q=&limit=` | | `{issues: [{key, title, status}]}`: the owner's issues, for the picker |
| GET `/api/time/jira/worklogs?date=` or `?month=YYYY-MM` | | `{date\|month, backend, worklogs: [{id, issue, title, start, seconds, comment}]}`: the owner's own worklogs, by local date |

The Jira routes answer 409 `jira_not_configured` (no backend), 502 `jira_refused` (Jira said 401: the owner's token was not refused, Jira's credential was), 502 `jira_forbidden`,
502 `jira_unavailable` (unreachable, 5xx, an unreadable answer, a redirect), 429 `jira_rate_limited`, 404 `jira_not_found`. No route writes a worklog to Jira; K5 adds it behind the owner's own click.

Event: `{"type":"trackerChanged"}` after the state, the current ticket, the open question or the data changed. The `notice` event gets two optional fields,
`actions: [{label, path, body}]` (more buttons after `action`) and `ms` (how long the toast stays): the switching question and the break reminders use them
(`notices.md` section 1).

## 18. Market watch (v0.0.3, `markets.md` section 9)

Off until the owner switches `settings.markets.enabled` on, on the screen (`PUT /api/settings {"markets": {...}}`: the settings of the section are saved there, not by a route of
their own; the section is protected, so the `settings` tool cannot touch it).

| Route | Body | Answer |
|---|---|---|
| GET `/api/markets` | | `{enabled, now, quiet, feeds: [{id, name, url, kind, note, enabled, custom, lastFetch, lastOk, failures, nextTry, error, items, title}], activeFeeds, sources: [{name, class, delayed, ready, failures, error, budget: {perMin, perDay}, usedToday}], stocksKey: {configured}, events24h, assets, types, model: {local, cloudHeadlines, available}}` |
| GET `/api/markets/watchlist` | | `{assets: [{ticker, name, aliases, class, price, changePct, ts, source, delayed, stale, note, spark: [30 closes]}]}` |
| PUT `/api/markets/watchlist` | `{assets: [{ticker, name?, aliases?, class: "crypto"\|"stock"}]}` | the same as GET; 400 for a repeated or odd ticker, more than 200 assets |
| GET `/api/markets/events?urgency=&asset=&type=&limit=` | | `{events: [event + sourceCount + details]}`, newest first; 400 for an unknown urgency or type (`price` is a type) |
| POST `/api/markets/events/:id/mute` | | `{text}`: the event's assets and tags muted for 4 hours; 404 when it is gone |
| POST `/api/markets/feeds/test` | `{url}` | `{ok: true, title, items, newest}` or `{ok: false, error}`: one fetch through the egress guard; a local or private address is refused like any web request |
| PUT `/api/markets/stocks-key` | `{key}` | `{configured: true}`; 16 to 128 printable characters without a space; kept in Secret Service (`kind=market-data`, `id=alphavantage`), else `<config>/market-data.secret` (0600); never returned |
| DELETE `/api/markets/stocks-key` | | 204 |
| POST `/api/markets/refresh` | | `{ran, changed}`; a pass now (the 5 minute rule per feed and the budgets of the sources still hold); `{ran: false}` while off |
| GET `/api/markets/rules` | | `{rules: [rule + words, text, state: {armed, lastFired, fired, lastEval, note}, now: {text} or {why}], conditions, limits}`; owner only |
| POST `/api/markets/rules` | `{name, ticker, condition, value, days?, cooldownHours?}` | 201, the rule, created OFF (`enabled` is ignored) with `notes`; 400 with the sentence of markets.md 13.2 |
| PUT `/api/markets/rules/:id` | the same fields | the rule, switched off and its state reset; 404 for no rule |
| PUT `/api/markets/rules/:id/enabled` | `{enabled}` | the rule; switching on a rule already true does not fire it |
| DELETE `/api/markets/rules/:id` | | 204 |
| POST `/api/markets/rules/backtest` | `{ruleId}` or `{rule: {...fields}}` or `{text}` | `{ok, name, rule, words, ticker, firstDay, lastDay, candles, skipped, evaluated, fires, fireList, horizons: [{days, n, missing, higher, lower, equal, tooFew, changes, dist}], worstDrawdown20, notes, series, limits, text}`; saves nothing; 400 with a sentence (no history, not on the watchlist) |
| GET `/api/markets/holdings` | | `{positions: [{ticker, name, class, currency, onWatchlist, quantity, avgPrice, cost, stop, lots: [{id, quantity, price, date, note}], price, ageSecs, current, delayed, note, value, gain, gainPct, dayChange, dayChangePct, stopDistancePct}], totals: [{currency, positions, counted, notCounted, cost, value, gain, gainPct, dayChange}], converted, limits}`; every amount is a string, null where there is no current price to give it; owner only (`markets.md` section 14) `converted` is `null` while the owner has not turned on the total in one currency, else `{enabled, currency, total: {currency, positions, counted, notCounted, cost, value, gain, gainPct, dayChange, rateDate, rates: [{currency, perEur}]} \| null, unknown: string \| null}` (`markets.md` section 14.11) |
| POST `/api/markets/holdings` | `{ticker, quantity, price, date?, note?}` (amounts as text) | 201, the position; 400 with the sentence of `markets.md` 14.1 (`quantity is a number above 0 with at most 8 decimals`, `X is not on the watchlist: ...`, `at most 50 lots for one asset`) |
| PUT `/api/markets/holdings/lots/:id` | the same fields (the ticker may be left out; it may not change) | the position; 404 `no lot 7`; 400 `a lot keeps its asset` |
| DELETE `/api/markets/holdings/lots/:id` | | 204; the last lot of a position takes its stop with it |
| PUT `/api/markets/holdings/:ticker/stop` | `{stop}` (a price as text, or null to clear) | the position; 400 `set a stop on a position you hold` or `stop is a number above 0 ...` |
| DELETE `/api/markets/holdings/:ticker` | | 204, the whole position and its stop; 404 `you hold no X` |

An event is `{id, title, firstTs, lastTs, sources: [{feed, feedName, link, title, ts}], assets, tags, classes, types, opinion, urgency, rule, why, numbers, kind: "news"|"price", alerted, held, told}`.

## 19. Artifacts and the image job (v0.0.3, `media.md`)

- `POST /api/sessions/:id/artifacts`: multipart field `file`, audio (WAV, MP3, OGG, WebM, M4A, FLAC) or a PDF document up to 40 MB (images go to `/images`); answers the
  artifact `{id, kind, mime, bytes, width?, height?, seconds?, madeBy: {provider, model}, prompt?, at, name?}`. 404 for no session, 413 over 24 MB,
  415 for another type, 409 when the conversation holds 200 artifacts.
- `GET /api/sessions/:id/artifacts/:artifactId`: the file (`Content-Type` as stored, `Cache-Control: private`, `X-Content-Type-Options:
  nosniff`, `Content-Disposition: inline; filename="<artifactId>.<ext>"`, `Accept-Ranges: bytes`, bearer token), streamed; `Range: bytes=`
  answers 206 with `Content-Range`, 416 outside the file (media.md section 9.5). `GET .../meta`: the JSON above.
- `POST /api/sessions/:id/artifacts/:artifactId/telegram`: sends the file to the paired chat (`sendPhoto`, `sendVoice` for OGG and MP3,
  else `sendDocument`); only the owner's click calls it. 409 when no chat is paired, 502 with Telegram's reason when it refuses, 413 for a
  file over 50 MB (not read nor sent; the message names the file's path on this machine).
- `GET /api/models` has `image` and the fields `makes`, `accepts`, `imagePrice`; `GET /api/providers` the capability fields of `models.md` section 19;
  `PUT /api/settings` takes `imageModel`.

### 19.1 Media jobs (v0.0.3, `media.md` section 9)

The owner's routes (the API token; an agent token gets 403 like on every owner route). A job is
`{id, sessionId, kind: "video"|"music", provider, model, state, prompt, params: {seconds?, aspect?, resolution?, instrumental?}, artifact: string|null,
error: string|null, sync: bool, estimate: string, createdAt, deadlineAt, updatedAt}` (`state` one of `submitting`, `running`, `downloading`, `done`,
`failed`, `refused`, `cancelled`, `timed_out`, `lost`, `paid_not_stored`; `estimate` the cost text, e.g. `estimated 0.70 USD`). No key, remote id or
ledger id is in it.

| Method and path | Body | Answer |
|---|---|---|
| GET `/api/media/jobs?session=<id>` | | `{jobs: Job[]}`: the jobs of that conversation (all when `session` is left out), newest first, at most 200 |
| GET `/api/media/jobs/:id?session=<id>` | | `Job`; 404 `no media job <id> in this conversation` (also when `session` is another conversation or left out) |
| POST `/api/media/jobs/:id/cancel?session=<id>` | | `Job` as it is after the cancel; 409 `the job already ended (<state>)`; 404 as above |
| POST `/api/media/jobs/:id/retry?session=<id>` | | `Job` (state `downloading`: the runner polls it at once); 409 unless the state is `paid_not_stored`, 409 `busy` while KAgent has its 4 open jobs or the conversation its 2 (checked with the move in one transaction); 404 as above |

- `GET /api/models` gains the lists `video` and `music` (models whose effective outputs hold `video`, or `audio` and are not speech or live).
  `PUT /api/settings` takes `videoModel` and `musicModel` and refuses (400) a model that does not make that kind.
- `GET /api/models` gains the list `decision` (`decision.md`): the enabled decision models, each row with `"decision": true`; no other list
  holds one. `PUT /api/settings` takes `decisionModel` (`""` or `null` for none) and refuses (400, `"<ref> is not a decision model"`) anything
  but an enabled decision model; every other model setting, `agents.workerModel` and the routes refuse a decision model.

## 19b. Training (v0.0.3, `training.md` section 14)

The owner's routes (the API token); no tool of the agent calls them. Errors as in section 1: 400 `invalid_input` (a config that breaks a rule: the message names it),
404 `not_found`, 409 `conflict` (another run is going, a state that does not allow it), 502 where the local runtime answers an error.

| Route | Body / query | Answer |
|---|---|---|
| GET `/api/training` | | `{settings, window: {from, to}, validator: {available, sandbox: {mechanism, scope, tried[], missing}, cargo: {path, clippy} \| null, cargoMissing, requireClippy}, taxonomy, students: [{student, fit, offered, fitNote}], env, card: {loaded[], vramTotalMb, vramFreeMb, now, inWindow}, runs: [RunSummary], going}` |
| GET `/api/training/teacher` | `?ref=<provider>::<model>` | `{teacher: {modelRef, name, tools, local, onThisMachine}, priced, terms}` (`onThisMachine`: training.md section 18.3, loopback only); `terms` (the one sentence) only for a hosted teacher; 400 for a ref that cannot be used |
| POST `/api/training/estimate` | `{config}` | `{estimate: {requests, costUsd \| null, minutes: {generate, validate, train, evaluate, total}, diskGb, notes[]}, problems[], terms}` |
| POST `/api/training/runs` | `{config}` | 201 `{run}`: makes the folder and starts the run; 409 while another is going |
| GET `/api/training/runs/:id` | | `{run}`: the summary and `config`, `train {step, total, loss, checkpoint}`, `loss[{step, loss}]`, `eval`, `log[]`, `files[{name, bytes, dir}]`, `topRejections[]`, `topDropped[]` |
| POST `/api/training/runs/:id/pause` | | 202; the run stops starting work and pauses (kind `owner`), a training one at its next checkpoint |
| POST `/api/training/runs/:id/resume` | `{budget?}` | 202 `{run}`; a paused run that does not continue by itself, or a failed one; a larger `budget` after a cap |
| POST `/api/training/runs/:id/cancel` | | 202; the process groups end, the files stay |
| DELETE `/api/training/runs/:id` | | 204; the folder of a run that is not going |
| POST `/api/training/runs/:id/use` | `{job: "fast" \| "subagent:<profile>"}` | `{job, model, name}`; only for an offered model; `coder:<profile>` is 400 (no model setting) |
| POST `/api/training/env/setup` | | 202 `{env}`: the click that makes the Python environment; 409 when it is ready or running |
| DELETE `/api/training/env/setup` | | 202: stops the setup |
| POST `/api/training/code/preview` | `{folder}` | `{folder, tracked, usable, notRead, files[] (at most 200), leftOut: {name, ignored, link, unreadable, size, binary, secret}}`: the checks and the scan of a folder of the owner's code (`training.md` section 18.3); never file content; 400 with the refusal |
| GET `/api/training/datasets` | | `{datasets: [Dataset], licences: [{id, name}]}` |
| POST `/api/training/datasets` | `{path, licence?}` | 201 `{dataset}`: `{id, name, path, files[], rows, sha256, licence, licenceFrom, origin, addedAt}`; 400 with the refusal (section 18.4) |
| DELETE `/api/training/datasets/:id` | | 204; the registry entry only, the files are never deleted; 404 unknown |

**Datasets from the Hub** (`datasets.md`; all owner-token routes, an agent token or a run token is refused; bodies refuse unknown keys):

| Route | Body | Answer |
|---|---|---|
| POST `/api/training/hub/preview` | `{repo}` (`author/name` or the dataset's Hub URL) | 200 `Preview` (commit, card facts, README, viewer state, splits, first rows, files and the ones not offered, mapping guess, free bytes); 400, 404, 409 (gated), 429 `{error: {code: "rate_limited", message}, waitS, bucket}`, 502 |
| POST `/api/training/hub/preview/rows` | `{previewId, config, split}` | 200 `RowsView`, or `{viewer}` when the viewer has none; 404 unknown or expired preview |
| GET `/api/training/hub/datasets` | | 200 `{items, limits: {maxFiles, maxTotalGb, warnGb, maxFileGb}}`; an item has per-file `doneBytes` and its state |
| POST `/api/training/hub/datasets` | `{previewId, source: "repo"\|"parquet", files[], mapping, licenceRead, licence?}` | 202 `{item}`; 400 (body, a file not offered, limits, licence not ticked), 404 (preview expired), 409 (changed on the Hub, already there, not enough disk, protected models folder) |
| POST `/api/training/hub/datasets/:key/cancel` | | 204; 409 while preparing, or during a Move or a migration of the models folder |
| POST `/api/training/hub/datasets/:key/prepare` | | 202; 409 unless the item is `needsPrepare`, or `failed` with every file done; 409 during a Move or a migration |
| DELETE `/api/training/hub/datasets/:key` | | 200 `{leftInPlace[]}`; 409 while preparing, during a Move or a migration, when the folder moved or became a link, or when the models folder is not there |

`RunConfig` is `{name, language: "rust", sources: ["taxonomy", "code"?, "dataset"?], code: [{folder, sendToTeacher}], codeShare, datasets: [{id, max}], teacher, budget: {samples, maxUsd, maxRequests, requestsPerMinute, concurrency}, student, when: "now" \| "window", seed, tryPipeline}`;
unknown keys are refused. A run's `state` is `preparing`, `generating`, `validating`, `training`, `evaluating`, `done`, `paused`, `failed` or `cancelled`; `pause` is `{kind, message}`
with `kind` one of `owner`, `budget-dollars`, `budget-requests`, `restart`, `environment`, `window`, `card`, `sandbox`.

## 20. The agent routes (v0.0.3, `agent-integration.md` section 3)

Their own door, mounted beside the nested API: `Authorization: Bearer <agent token>` (`at_...`), and nothing else is accepted there, the owner's token
included; an agent token is refused (401) by every other route (the walk test `agent_api/tests_walk.rs`). Every answer is the envelope
`{apiVersion, ok, untrusted, marker?, note?, data}` or `{apiVersion, ok: false, error: {code, message}}` (codes: `unauthorized` 401, `refused` 403,
`needs_proposal` 403, `invalid_input` 400, `not_found` 404, `rate_limited` and `too_many_proposals` 429, `unavailable` 503). Text of the machine is between
`<<kagent-data MARKER>>` and `<<end MARKER>>`.

| Route | Body / query | Answer (`data`) |
|---|---|---|
| GET `/api/agent/status` | | `version`, `token`, `permissionMode {mode, words}`, `canDo`, `allow`, `tools`, `limits`, `rule` |
| GET `/api/agent/diagnose` | `?area=cpu\|memory\|disk\|services\|network\|all` | `area`, `score`, `checks[{name,status,detail,penalty}]`, `system` |
| GET `/api/agent/tools` | | `tools[{name, group, description, inputSchema, readOnly, destructive, privileged, risk, access, callable, proposable}]` |
| POST `/api/agent/call` | `{tool, input?}` | `{tool, status, output, outputCut, durationMs}`; a tool that is not read-only: 403 `needs_proposal` or `refused`, nothing runs |
| GET `/api/agent/changes` | `?limit=` | `changes[{id, ts, tool, summary, status, undoable}]` of this token only |
| POST `/api/agent/propose` | `{reason (300), calls: [{tool, input?}] (1-5)}` | `{kind: "proposal", proposalId, status: "pending_approval", expiresAt, calls, reason}`; raises the owner's card |
| GET `/api/agent/proposals/:id` | | the same, to poll (`pending_approval`, `approved`, `denied`, `expired`, `cancelled`, `applying`, `applied`, `failed`) |
| POST `/api/agent/apply` | `{proposalId, waitSec? (0-60, default 25)}` and nothing else | `{kind: "apply", proposalId, status, calls[{status, output}], changeIds, via}`; `pending_approval` when the wait ends |
| POST `/api/agent/undo` | `{changeId, reason?}` | a proposal of `undo_change` for a change made through this token (404 for any other) |

Limits per token: 60 requests a minute, 4 calls at once, 16 KiB of output an answer, 256 KiB a minute (429 with `Retry-After`).
A token that keeps running into them, and wrong tokens, are slowed and then locked (429 `locked` with `Retry-After`,
`agent-integration.md` section 3.2). The owner's routes: `GET /api/agent-tokens` adds `locks[{tokenId, name, until, secs, level,
reason}]`; `POST /api/agent-tokens/:id/unlock` (`wrong` for the wrong-token count) clears one, 404 when there is none.

## 21. The end of a turn is part of the conversation (v0.0.3, 2026-11-30)

A turn that ended without an answer must leave a trace in the conversation, also after a reload (2026-11-29: two messages of the owner and nothing else).

- `SessionMeta.lastTurn` (in the meta file, written atomically like every other meta field; returned by `GET /api/sessions/:id` and in the list):
  `{turnId, status: "running"|"completed"|"failed"|"cancelled", error?, class?: "quota"|"key"|"busy"|"down"|"other", model, at, paused?}`.
  `paused: true` (left out when false): the work the owner stopped (a `cancelled` turn before) is still paused after this turn, which only
  answered small talk (agent-loop.md H.2a); it is carried into the `running` record of the next turn, so a restart keeps it.
  `byOwner: true` (left out when false): the owner's own message started the turn (typed, said, or from their Telegram); a retry keeps it.
  `model` is the reference of the model that was asked last, `at` the time of the end (of the start, while `running`).
  `error` is plain text: redacted with the daemon's redactor and cut at 300 characters. `class` is `ErrorClass::of(error)` and only on `failed`.
- It is NOT a message: it never goes to a model, is not counted in `messageCount` and compaction ignores it. A new turn replaces it at its start
  (`running`), and its end replaces that. `running` is never drawn; it exists so a restart can tell a turn that was cut off.
- At the start of the daemon, every conversation whose `lastTurn` is `running` gets `failed` with the error "the daemon was restarted while
  this turn ran" (`Agent::mark_interrupted_turns`, before the server listens).
- `POST /api/sessions/:id/retry` (no body): starts a turn on the stored history without appending a message. `{status: "started", turnId}`;
  409 `conflict` while a turn runs, 400 `invalid_input` when the history does not end where a model can go on: it ends with the owner's message,
  or with tool calls and their results of a turn that was cut off; it is 400 for an empty history and when the last message is an answer; 404
  unknown session; 409 for the session of a subagent. The messages stay as they are (the owner's message is not copied).
  The turn is what it was: a retry of a turn a report started is that report's turn again (its `via` and `byOwner`), so what is refused
  there (`alerts.md` section 1.1, rule 3) stays refused, and work the owner stopped stays paused in it (agent-loop.md H.2a).
- The chat draws `lastTurn` under the last message when its status is `failed` ("No answer: <error>", the model's name, "Try again" and
  "Choose another model") or `cancelled` ("Stopped." and "Try again"). Text only, never Markdown or HTML. A failed turn whose conversation
  ends with an answer in words (the last stored message that is not a note is the assistant's and has text: the model's words or the
  daemon's account at the request limit, context.md section 5) is not "No answer": it reads "Stopped: <error>", and the limit's error
  "stopped after N model requests (max iterations)" reads "Stopped: N model requests (the limit)"; the same buttons (2026-12-18, #297),
  except that after the limit the first button reads "Continue": a turn that failed at the request limit can be continued although
  the conversation ends with an answer (the account). `retry` then starts a turn on the stored history with a fresh budget, and that
  turn stores a note of the daemon at its first request, "The owner asked to go on after the request limit of the last turn: go on
  with the work from where it stopped. This turn has a new budget of requests." A retry that starts no turn (409, another turn took the
  conversation first) stores no note (review of 2026-12-18). After any other answer `retry` stays 400 "the last message is an answer". `turnFinished` makes the page set the
  same value at once; `turnStarted` clears it.
- Waiting (`ui-performance.md` section 5): from `turnStarted` to the first `textDelta`, `reasoningDelta` or tool call the stream place shows
  "Waiting for <model>... <n> s" and the latest notice with the key `turn:<turnId>:status`, and "Stop" after 20 s.

## 27. Media budgets and recipes (v0.0.3, `media.md` section 8)

| Method and path | Body | Answer |
|---|---|---|
| GET `/api/media/budget` | | `{budgets: [{currency, day: {limit, spent, left, estimated, over}\|null, month: {...}\|null, spentToday, spentMonth}], unpriced: {today, month}, day, month}`; amounts are decimal text, `estimated` is the part of `spent` the provider did not confirm; a currency with spend and no budget has `day` and `month` null |
| GET `/api/media/recipes` | | `{recipes: [{name, description, source, enabled, shadowed, recipe: {tool, model, settings, template, variables}\|null, problem: string\|null}]}`: every skill with a `recipe` block |
| POST `/api/media/recipes` | `{name, description?, recipe}` | 201 `{name, description, source: "user", enabled, recipe}`; written as a skill of the owner through the skills API: 400 for a bad name, an unknown key (a `price` among them), a template with a place that is not declared, a model that is not `provider::model`; 409 when the name exists |
| PUT `/api/media/recipes/:name` | `{description?, recipe?}` | the same answer; 404 unknown, 409 for a recipe that is imported or bundled (change it on the Skills page) |
| DELETE `/api/media/recipes/:name` | | 204; 409 for an imported or bundled one, 400 for a skill that is not a recipe |
| POST `/api/media/recipes/:name/render` | `{variables?: {name: text}}` | `{name, tool, prompt, input, estimate: {kind: "free"\|"priced"\|"unknown", text, amount?, currency?, why?}\|null, budgetLeft}`; 400 for a missing required variable, an unknown one or a model that is not set up; nothing is sent or spent |
| PUT `/api/settings` | `{media: {budgets?, speechPrices?}}` | as section 2; `null` removes a currency or a price; 400 for a currency that is not three capital letters, a limit that is not above 0 or has over 6 decimals, a price in a unit the tool cannot use |

The tool `recipe_run {name, variables}` (group `media`) is not a route: it runs a recipe in the chat with the card of the tool the recipe names.


## 28. Project provider rules (v0.0.3, `routes.md` section 12)

| Route | Body | Answer |
|---|---|---|
| `GET /api/project-rules/view?folder=` | | `{folder, rule: {mode, providers?, coders?}\|null, inherited: string\|null, text: string\|null, providers: [{id, name, baseUrl, local, enabled, allowed, credentials: [{name, allowed}]}], coders: [{profile, tool, allowed, sendsTo}], notCovered: [{what, sends}], refusedNow: {brain: string\|null, workflows: [{name, refused: [{role, worker, why}]}]}}`; 400 for a folder that is not absolute. No key in it |

Changes to earlier answers (additions only):

- The rule is written with `PUT /api/settings {"projectRules": {"rules": {"<folder>": {...} | null}}}` (owner only; config.md section 27). The agent routes
  (`/api/agent/*`), the MCP server and the `settings` tool cannot write it.
- A run's view (`GET /api/runs/:id` and the other answers of section 13 that return a run) gains `providerRule: {text, refused: [{task, role, worker, why}]}`
  or `null` when the project has no rule that restricts anything.
- `POST /api/runs` is refused (400) when the planner, the reviewer or the default implementer is refused by the project's rule ("the reviewer (reviewer): not
  sent: project acme allows only local providers; ..."); `POST /api/runs/:id/plan {"action": "approve"}` is refused (409) while a task's worker is;
  `POST /api/runs/:id/tasks/:task/continue` with a model the rule refuses is a 400 with the sentence.
- A turn whose request the rule refused ends `failed` with the sentence as its error (`lastTurn.error`, section 21): `not sent: project <name> allows only
  local providers; <model> is at <provider> (<address>)`.

## 29. The root helper's state, Stop of an upgrade (v0.0.3, `priv-ops.md` sections 6 to 8)

| Method and path | Body | Answer |
|---|---|---|
| GET `/api/root` | | `{helper: "installed"\|"missing"\|"unsafe", privilege, info: {api, version, ops, rootShell}\|null, expectedApi, daemonVersion, older: bool, rootShell: "on"\|"off"\|"unknown", note, commands: {reinstall: [..], enable: [..], disable: [..]}}`. `info` is asked of the helper only with the privilege method `sudo`, at most every 30 s. The commands are printed for the owner; KAgent never runs them. |
| POST `/api/package/stop` | | `{ok, message}`: the helper's `package_stop` answer ("stop requested", "installing: cannot be stopped safely", "no package operation runs"). |

Both are owner routes (the session token), not agent routes.

Event `toolProgress` (`/ws`): `{sessionId, callId, text, phase: "prepare"|"download"|"install"|"done", stoppable}` while an update or
upgrade runs. `text` is the package manager's line: untrusted, shown escaped. `done` ends it (also when the turn was cancelled and the
upgrade went on to its end).

An approval card (`approvalRequested`) has two more fields: `rootAction` (an update, upgrade or root shell command: never rememberable,
answered by a click; by voice only when `voiceOk`) and `voiceOk`.

## 30. The network guard (v0.0.3, `network-guard.md` section 12)

| Method and path | Body | Answer | Stage |
|---|---|---|---|
| POST `/api/net/unblock` | `{address, alsoUnknown?}` | `{removed, leftUnknown}`: removes the entries of `kagent-block` for that address that the registry holds; with `alsoUnknown` also those it does not know (blocks made before N1, or by hand); the `kagentd router-unblock` command never sends it. Journaled and audited. Refused over plain HTTP to the router. | N1 |
| GET `/api/netguard` | | `{blocking: {enabled, caps, used}, router: {ok}, containmentReady, pauseUntil, counts}` | N3 |
| GET `/api/netguard/devices`, `/connections?device=`, `/rates`, `/names?addr=`, `/blocks`, `/lists`, `/dns?device=&minutes=` | | cleaned rows | N3, N9 |
| POST `/api/netguard/blocks` | `{target, minutes, reason?, alertId?, dryRun?}` | `{ok, blockId, until, containment}`, a dry run's plan, or `{error: {code: "refused" or "router", message}}` (400, 502) | N6 |
| DELETE `/api/netguard/blocks/:id` | | unblock of exactly that entry | N6 |
| POST `/api/netguard/quarantine` | `{device, minutes, reason?, alertId?, dryRun?}` (IP or MAC) | as the block | N6 |
| GET `/api/netguard/lockdown` | | `{active, secondsLeft, until, blockId, madeByKAgent, rule, routerOk, blockingEnabled, minutes}`: the remaining time read from the router (`network-guard.md` section 22.4) | N8 |
| POST `/api/netguard/lockdown` | `{minutes, dryRun?}` (5 to 60, default 10) | `{ok, blockId, until, text}`, a dry run's `{ok, minutes, timeout, until}`, or 400 `refused` (switch off, the `kagent:lockdown` rule missing, minutes out of range, one already on) and 502 `router` (the router does not answer) | N8 |
| DELETE `/api/netguard/lockdown` | | End now: `{ok, removed, text}`, deletes exactly the registry's lockdown entry | N8 |
| GET `/api/netguard/dns?device=&minutes=` | | `{device, rows: [{ts, name, type, qtype}], session}`, cleaned (`network-guard.md` section 23.5) | N9 |
| GET `/api/netguard/dns/session` | | `{enabled, running, device, until, secondsLeft, received, dropped, foreign, sessionMinutes, lastError}` | N9 |
| POST, DELETE `/api/netguard/dns/session` | `{device, minutes, dryRun?}` | start a session of the router's sniffer for one device (1 to `dns.sessionMinutes` minutes), or Stop it | N9 |
| GET `/api/netguard/capture` | | `{interfaces: [{name, default}], helper: {status, supports, note}, commands}`: what the capture card offers (`network-guard.md` section 24.6) | N10 |
| POST `/api/netguard/capture` | `{iface, seconds, kind}` (1 to 30 s, `dns` or `conns`) | the helper's capture, read again and cleaned (section 24.3), or 400 `refused` (a bad field, an old helper with the reinstall lines) and 502 `helper` (no answer) | N10 |
| POST `/api/netguard/remove-all` | | | N6 |
| PUT `/api/netguard/lists/:kind` | `{values: [{value, note}]}` | `{ok, count}`; POST `{value, note}` adds one, DELETE `?value=` removes one; 409 `unblock_first` | N6 |
| PUT `/api/netguard/devices/:mac/name` | `{name}` | the owner's name of a device | N6 |
| GET `/api/netguard/alerts/:id/targets`, `/api/netguard/setup` | | `{device, remote, deviceName}`; `{pc, lines}` | N6 |
| POST `/api/netguard/pause` | `{minutes}` (1 to 480) | | N6 |

Every mutating route is the owner's (the session token); an agent token gets the read routes only, and only when the owner allows the
`network` group for agents (S-30). No tool reaches the lockdown or a DNS session: they are these routes only. Every string from the network in an answer is cleaned (`network-guard.md` section 7); the page shows it
as text.

## 31. Home Assistant (v0.0.3, `home-assistant.md` section 8)

| Route | Body | Answer |
|---|---|---|
| GET `/api/home-assistant` | | `{enabled, url, maxEntities, hasToken, tokenFor}`; never the token |
| PUT `/api/home-assistant/token` | `{token}` (one line, printable, no spaces, at most 4096) | the view; stored for the origin set now |
| DELETE `/api/home-assistant/token` | | the view |
| POST `/api/home-assistant/test` | | `{ok, version, location, entities, message}`: `GET /api/`, `/api/config`, `/api/states` of the configured origin only, no redirect followed; an error is cleaned and holds no token |

The owner's routes only (the session token): an agent token and a capture key are refused, and the tool `home` is on the `NEVER` list of `/api/agent/call`.

## 32. What is new (v0.0.3, `whats-new.md` section 7)

| Route | Body | Answer |
|---|---|---|
| GET `/api/whats-new` | | `{installed, versions: [{version, summaries: [{area, text}], features: [{id, area, title, text, steps, pictures, notTried}], lines: [{area, text, notTried}]}]}`, newest version first, `installed` = `versions[0].version`; the embedded list, checked when it is read; always 200: a list that is not valid is served empty (`installed` "", `versions` []) with one line in the log |

`GET /api/state` has `whatsNew`: the installed version (`"v0.0.3"`). The owner's token only (a read, no side effect); an agent token is
refused. The pictures are files of the web build, `/whats-new/<name>.png`, served from the same origin as the page.

## 33. Pull request readiness (v0.0.3, `pr-readiness.md` section 8)

Owner token only (an agent token gets 403). Every answer passes the redactor; GitHub's text appears only cleaned and cut.

| Route | Body | Answer |
|---|---|---|
| GET `/api/readiness` | | `{enabled, ghStatus: {state, path?, why?}, calls: {used, cap, resetsAt}, watches: [Watch]}` |
| POST `/api/runs/{id}/pulls/{task}/watch` | `{pr: "12" \| "https://github.com/<owner>/<name>/pull/12"}` | the watch; 400 bad input, 404 no run or task, 409 off, not pushed, not `github.com`, repository refused, 10 active or already watched |
| POST `/api/runs/{id}/pulls/{task}/watch/check` | | the watch; 429 when read under 60 s ago or the hourly cap is used, with the time |
| DELETE `/api/runs/{id}/pulls/{task}/watch` | | the ended watch (`stopped`) |

## 34. Remote access (v0.0.4, `remote.md`, `remote-app.md`)

Three doors. **Window**: the owner's token and KAgent's own `Origin` (else 403 `not_the_window`); the Gateway key gets 403 `machine_only`. **Both**: the owner's
token, or the Gateway key with a Paired device. **Device**: the Gateway key with a Paired device; the owner's token gets 403 `forbidden`. An agent token gets 403
everywhere here.

| Method and path | Door | Body | Answer and errors |
|---|---|---|---|
| GET `/api/remote` | both | | `RemoteView` |
| PUT `/api/remote/settings` | window | a part of `settings.remote` | `RemoteView`; 400 with the sentence of `remote.md` section 4.4, nothing saved |
| POST `/api/remote/key` | window | | `RemoteView`; issues the Gateway key (replaces one); the key is in no answer |
| DELETE `/api/remote/key` | window | | `{stoppedTurns, stoppedRuns}`: all remote access ends; 404 without a key |
| POST `/api/remote/pairing-code` | window | | `{payload, qr, expiresAt, ttlSec: 120}`, `payload` is the text of the QR code, `qr` its matrix `{size, rows}` (`rows[y][x]` `1` dark, no quiet zone; `remote.md` section 7.1); 409 with the sentence of `remote.md` section 7.2 |
| DELETE `/api/remote/pairing-code` | window | | 204; ends a code early, also when there is none |
| GET `/api/remote/devices` | both | | `{devices}`, as in `RemoteView` |
| DELETE `/api/remote/devices/:id` | both | | `{revoked, stoppedTurns, stoppedRuns}` (`remote.md` section 10); 404 `not_found`, also for one that is revoked already; 500 when the list could not be written: the device is still paired |
| PUT `/api/remote/push/credential` | window | `{serviceAccount: string}` (16 KB) | `RemoteView`; 400 for a wrong shape or another project; never returned |
| DELETE `/api/remote/push/credential` | window | | `RemoteView` |
| POST `/api/remote/push/test` | window | `{device}` | `{ok, error?}`: one wake-up; 404 unknown device, 409 `conflict` push is off or the device has no push address |
| GET `/api/remote/push` | device | | `{enabled, projectId, applicationId, apiKey, senderId, registered}` (client values, no secret) |
| PUT `/api/remote/push/address` | device | `{address}` (1 to 4096 printable characters) | 204; for the asking device only; 409 `conflict` while push is off |
| DELETE `/api/remote/push/address` | device | | 204 |
| GET `/api/remote/attention` | device | | `{items: [{id, kind: "approval"\|"alert"\|"turn"\|"run", target, sessionId?, title, at}]}`: what still needs the owner (`remote-app.md` section 4.3) |
| POST `/api/remote/attention/seen` | device | `{ids: [string]}` (1 to 50) | 204; unknown ids are ignored |
| POST `/api/remote/step-up/challenge` | device | `{kind: "approval", requestId, decision}` or `{kind: "request", method, target, bodySha256}` | `{challengeId, content, statement, expiresAt}` (`remote.md` section 9.3); 400 for another shape or a request that needs none; 404 no such card; 429 `slow_down` with `Retry-After` |

`RemoteView`: `{settings, key: {issued, issuedAt: string|null}, gateway: {state: "off"|"starting"|"running"|"refused"|"lost", status: number|null, sentence: string|null, address, port,
fingerprint: string|null, version: string|null, since: string|null}, devices: [{id, name, pairedAt, lastSeen: string|null, connected, failures, push: bool, thisDevice: bool}], pairing:
{expiresAt, wrong} | null, pairingStopped: bool, push: {credential: bool, lastError: string|null}, limits: {devices: 10}}`. No key, hash, code, public key, credential or push address is in it. A request without a Paired device also gets `candidates: [{address, interface, kind: "lan"|"vpn"|"other", preferred, modes: ["lan"|"vpn"|"public"]}]` (`remote.md` section 6.5); a Paired device's answer has no such key.

The Gateway's own door (the Gateway key without a device; the owner's token is 401; never forwarded):

| Method and path | Body | Answer |
|---|---|---|
| GET `/api/gateway/control` | WebSocket, the key in the bearer header | the messages of `remote.md` section 6.3 |
| POST `/api/gateway/pair` | `{v, name, deviceKey, stepUpKey, proof, deviceSig, stepUpSig}` | `{deviceId, name, machine}`; 403 `no_code`, `wrong_code`, `wrong_key`, `locked`; 400; 409 (`remote.md` section 7.4) |

Codes a remote origin can get on any route: 401 `gateway_key_refused`; 403 `remote_off`, `unknown_device`, `device_revoked`, `machine_only`, `step_up_required`, `step_up_unknown`,
`step_up_expired`, `step_up_mismatch`, `step_up_bad_signature`; 429 `slow_down`. The Step-up travels in `X-KAgent-Step-Up: <challengeId>.<signature>` on the unchanged request.
The Gateway answers `GET /gateway/health`, `GET /gateway/version` and `GET /gateway/apk` itself (`remote.md` section 8.5; 404 `not_found`, 416 `range_not_satisfiable`).
The Gateway itself adds 426 `app_too_old` (not built yet), 429 `rate_limited`, 503 `daemon_unreachable` and `gateway_key_refused`, 504 `timeout`, in the error shape of section 1.

Additions to earlier answers: `lastTurn` (section 21) has `startedBy: {device, name, remoteSession}` when a Paired device started the turn, and so have a workflow run and a comparison it started. Event `{"type":"remoteChanged"}` after a pairing, a revoke, a change of
the settings, the key, the pairing code or the Gateway's state: read `GET /api/remote` again. A `/ws` or `/live` socket of a revoked device closes with 4003.

## 35. Event triggers (v0.0.3, `triggers.md`)

Owner token only (an agent token gets 403). Every answer passes the redactor; the text of an event is data, shown as text.

| Route | Body | Answer |
|---|---|---|
| GET `/api/triggers` | | `{triggers: [TriggerView], workflows: [{name, hash}], flows: [{name, hash}], permissionMode, problem: string \| null}`, `hash` the hash of the workflow and its profiles, to send back as `definitionHash` (`triggers.md` section 2, rule 3), `flows` the ones whose start node allows a trigger, `permissionMode` the one now; a TriggerView is the trigger without `mac`, with `problem` (its signature fails, in words, or null), `definitionChanged`, `changed` (why the approval does not hold now, in words, or null), `workflowProblem`, `sourceText`, `lastStart {at, run} \| null`, `unstarted: [Receipt]`, `mismatch {key, at} \| null`, `queued {key, at} \| null`, `poll {at, problem} \| null` |
| POST `/api/triggers` | `{name, workflow or flow, definitionHash, project, goal, source, policy?, onApproval?}` | `201` the view, `enabled: false` always; 400 naming the field; 409 a taken name, more than 50, a hash that is not the workflow's now |
| PUT `/api/triggers/:id` | any of the fields above and `enabled` | the view; a new `workflow`, `flow` or `project` needs the `definitionHash`; the approval stays unless `definitionHash` is given; a trigger with a `problem` needs `name`, `workflow`, `definitionHash`, `project`, `goal`, `source`, `policy` and `onApproval` together (409 else); 404; 409 |
| DELETE `/api/triggers/:id` | | 204: the trigger with its receipts and decisions |
| GET `/api/triggers/:id/decisions` | | `{decisions: [{at, slot, decision, reason, count?, key?, run?}]}`, oldest first |
| POST `/api/triggers/:id/receipts/:hash/start` | | `{run}`: Start now of a receipt that is `claimed` or `refused`; 404; 409 when it has started, the trigger is off, its filters or the chain limit say no, the approval does not hold, or the engine refuses |
| POST `/api/triggers/:id/mismatch/dismiss` | | the view, `mismatch: null` |

The Run's JSON has `trigger {id, key, depth}` and `event` when a trigger started it.

## 36. Security checks (`security-checks.md` section 11)

Owner's UI token only (an agent token gets 403). A paired phone passes to `GET /api/seccheck`, `GET .../runs/:id`, `GET .../findings`, `GET .../guide` and `POST .../runs/:id/stop`; every other route needs a Step-up
(`security-checks.md` section 22). For a phone a target leaves out `token` and `decoys` and has `withheld: ["decoys", "token"]` with what it left out; a finding leaves out `acceptedReason` and `claim` in the same way. Errors are `{error: {code, message}}`.

| Method and path | Body | Answer and errors |
|---|---|---|
| GET `/api/seccheck` | | `{revision (of the section as it stands, `security-checks.md` section 4), enabled, cloudReports, changedOutside, pending? {enabled, cloudReports, thisPc, watchedServers} (only while `changedOutside`: what a confirm puts in force), targets, checks, notChecked, trusted, thisPc {on, trustedPrograms, stuck?, last?: {at, processes, beyond, unread, found, certsSkipped}}}` (`security-checks.md` section 19.7); a target of kind `server` has `signs {on, behindProxy, last?: {at, state, notes, judged, unparsed, dropped}}` (`security-checks.md` section 19) |
| POST `/api/seccheck/settings/confirm` | `{revision?}` or none | 204: the list is validated, targets without a proof row go, the section is sealed (`security-checks.md` section 4); 400 `bad_revision`; 409 `unreadable`, `revision_changed` |
| PUT `/api/settings` | `{seccheck: {revision?, enabled?, cloudReports?, signs?}}` | the settings; with a `revision` that is no longer the section's: 409 `revision_changed`, nothing is saved; 400 `bad_revision` |
| POST `/api/seccheck/targets` | `{kind, value, label?}` | 201, the target; 400 `bad_target`; 409 `duplicate`, `too_many` |
| DELETE `/api/seccheck/targets/:id` | | 204; 404 `not_found`; 409 `busy` |
| POST `/api/seccheck/targets/:id/decoys` | | the target, with `decoys {paths, robots, nginx}` (`security-checks.md` section 19.8): made, or replaced by new ones; 404; 400 `wrong_kind`; 409 `off`. For the owner's page a server target of `GET /api/seccheck` holds them too |
| DELETE `/api/seccheck/targets/:id/decoys` | | 204; 404 |
| GET `/api/seccheck/targets/:id/secrets` | | `{id, token?, decoys? {paths, robots, nginx}}`, `no-store`; 404; 500 `audit_failed` (`security-checks.md` section 22.2) |
| POST `/api/seccheck/selftest` | `{check?}` | `{lines: [text]}`: the self test on built fixtures, one line per check after the first; 400 `unknown_check`; 409 `off`, `busy`; 500 `audit_failed`, `selftest_failed` |
| POST `/api/seccheck/targets/:id/audit` | | 202 `{runId}`: a deep audit of a repository (`security-checks.md` section 21); 404; 400 `wrong_kind`; 409 `off`, `changed_outside`, `no_model`, `not_proven`, `lapsed`, `busy`; 500 `audit_failed` |
| POST `/api/seccheck/targets/:id/cloud-code` | `{on}` | the target. A target of kind `repo` has `audit {cloudCode, model? {name, local}, problem?, modelIfCloud? {name, local} (while the switch is off: the model with it on), requestsMax, minutesMax, going? {run, requests, area, areas, since}, last?: a run}`; 404; 400 `wrong_kind`, `bad_state`; 409 `changed_outside`; 500 `audit_failed` |
| POST `/api/seccheck/targets/:id/verify` | | the target; 404; 409 `not_proven`, `address_refused`, `changed_outside`; 500 `audit_failed` |
| POST `/api/seccheck/targets/:id/run` | `{check}` | 202 `{runId}`; 404; 400 `unknown_check`, `wrong_kind`; 409 `off`, `not_proven`, `lapsed`, `busy`; 500 `audit_failed` |
| POST `/api/seccheck/runs/:id/stop` | | `{state}`; 404; 409 `not_running` |
| GET `/api/seccheck/runs/:id` | | `{id, target, at, endedAt?, state, checks: [{check, version, outcome, why?}]}`; 404 |
| GET `/api/seccheck/findings?target=&state=` | | `{findings, assets, notChecked}`; a finding also has `ticket?`, `retests`, `retestsTotal`, and one of a deep audit `claim?` (a model's words) |
| POST `/api/seccheck/findings/:id/state` | `{state: "accepted", reason, until}` or `{state: "open"}` | the finding; 400 `bad_state`; 404 |
| GET `/api/seccheck/findings/:id/words` | | `{id, acceptedReason?, claim?}`, `no-store`; 404; 500 `audit_failed` (`security-checks.md` section 22.2) |
| GET `/api/seccheck/findings/:id/evidence/:sha` | | `{sha256, role, size, text}`; 404; 500 `evidence_mismatch` |
| POST `/api/seccheck/findings/:id/retest` | | 202 `{runId}`; 404; 409 `off`, `not_proven`, `lapsed`, `busy`, `changed_outside`; 500 `audit_failed` (`security-checks.md` section 20.3) |
| POST `/api/seccheck/findings/:id/ticket` | `{project}` (a folder or `inbox`) | `{ticket, created}`; 400 `bad_project`; 404; 409 `ticket_refused`; 500 `audit_failed` (20.2) |
| GET `/api/seccheck/findings/:id/export?format=` | | a download, `md`, `json`, `csv` or `zip`; 400 `bad_format`; 404; 409 `too_large`; 500 `evidence_mismatch`, `audit_failed` (20.4) |
| GET `/api/seccheck/targets/:id/export?format=` | | the same for the report of a target |
| GET `/api/seccheck/guide` | | `{points: [{id, point, why, coveredBy, check?, howToCheckByHand, results: [{target, said}]}]}` (20.5) |

## 37. Deep research (v0.0.4, `research.md` section 7)

| Route | Body | Answer |
|---|---|---|
| POST `/api/sessions/:id/research` | `{question, depth?: quick \| normal \| thorough, sites?: [host], without?: [host], maxCost?: "0.50"}` | 202 `{id}`; 400 a bad or unknown field; 404; 409 with the reason: one runs already, two run in the daemon, not a conversation of the owner, web search is off, no usable model, a project's rule |
| GET `/api/sessions/:id/research` | | `{research: [job], new}`, newest first. A job: `{id, by: owner \| agent \| unattended, question, depth, sites, without, model, reader, state, step, searches, pages, claims, maxPages, cost, maxCost, currency, startedAt, endedAt, error, hasReport}`; `cost` as in `spend.md` (`micro` null when the price is unknown), `maxCost` null then too. `new`, for the sheet: `{depth, depths: [{depth, pages, searches, minutes, maxCost}], model, reader, refusal, priced, currency}` |
| GET `/api/sessions/:id/research/:rid` | | the job with `report` (null while there is none) and `markdown`, the text of **Save** |
| POST `/api/sessions/:id/research/:rid/stop` | | 204; the first writes the report from what there is, the second ends it with none; 404 when it does not run |
| POST `/api/sessions/:id/research/:rid/write` | | 202 `{id}`: the report of an `interrupted` one from what it had found; 409 in any other state |

Event: `{"type":"researchUpdated","sessionId","id","state":"running|done|partial|failed|interrupted","step":"plan|search|read|write","pages","cost"}`.

## 38. Mailbox watches (v0.0.4, `mail-watch.md` section 10)

Owner token only (an agent token gets 403). Every answer passes the redactor. No route returns a password, a subject, a body or the
address of a sender that was refused.

| Route | Body | Answer |
|---|---|---|
| GET `/api/mail-watches` | | `{watches: [WatchView], problem: string \| null}`; `problem`: why the file cannot be used |
| POST `/api/mail-watches` | `{name, account {host, user, port?, mailbox?, pollSeconds?}, senders [{address, tools?}], auth {server}, what, model?, deliver?, maxBytes?, policy?}` | `201` the view, `enabled: false` always; 400 naming the rule or an unknown field; 409 a taken name |
| PUT `/api/mail-watches/:id` | the whole form and `enabled` | the view; 409 when `enabled` and the watch has no password, no model or no Check that passed for this account and this `auth.server`. Another `host`, `port` or `user` clears the stored password (`hasPassword: false`); 500 and nothing saved when it cannot be cleared |
| PUT `/api/mail-watches/:id/enabled` | exactly `{enabled: false}`, or `{enabled: true, revision}` with the `revision` of the view | the view; only `enabled` changes, and nothing is written in the asked state. 400 for any other body (on without `revision`, off with one, another field); 404; 409 `revision_changed` when the watch is not as it was seen, nothing saved; 409 `conflict` when a password, a model or a passed Check is missing, or the watch has a `problem`. Off on a watch with a `problem` is 200 and writes nothing. 500 when off could not be saved: the watch is stopped now and starts again with KAgent; 500 too when on could not be stored, and the watch stays as it was. On reads only mail that comes from then on |
| DELETE `/api/mail-watches/:id` | | 204: the watch and its password |
| PUT `/api/mail-watches/:id/password` | `{password}` (1 to 1024 characters, no control character) | 204; the count of refused logins starts again |
| POST `/api/mail-watches/:id/check` | | `{passed, connected, reason?, idle, headers, dmarc?}` |
| GET `/api/mail-watches/:id/decisions` | | `{decisions: [{at, slot, decision, reason, count?, key?}]}`, oldest first |
| POST `/api/mail-watches/:id/receipts/:hash/read` | | `{hash, at, state, reason, session}`: Read now of a receipt that is `claimed` or `failed`; 404; 409 when it was read, it is being read right now, the mailbox was numbered anew, the message is gone or is another, or it does not pass today's tests. A request that goes away does not end the reading; 500 when it broke |
| POST `/api/mail-watches/:id/mismatch/dismiss` | | 204 |

`WatchView`: the watch of `mail-watch.md` section 2 without `mac`, and `revision` (64 hex digits), `problem`, `hasPassword`, `checked`, `passwordRefused`,
`mismatch`, `receipts: [{hash, at, state, reason, session, reading}]` (the newest 50; `reading`: it is being read at this moment).
Events: `mailWatchChanged` after a change of the owner's and when a reading ended, whatever became of it;
`mailRead {watch, session}` after an answer was stored.

## 39. The goal of a conversation (v0.0.4, `session-goal.md` section 10)

| Route | Body | Answer |
|---|---|---|
| PUT `/api/sessions/:id/goal` | `{text, maxTurns?}` (1 to 2000 characters; 1 to 50, default 10); unknown fields are refused | `{goal}`; 400 `invalid_input` (not a chat, the text, the limit), 404, 409 `conflict` when the conversation has an active or paused goal |
| POST `/api/sessions/:id/goal/pause` | none | `{goal}`; 409 when no goal is active. A running goal turn is cancelled |
| POST `/api/sessions/:id/goal/resume` | none or `{maxTurns?}` | `{goal}`; 409 when no goal is paused or it is at its limit |
| DELETE `/api/sessions/:id/goal` | none | 204; 404 without a goal. A running goal turn is cancelled |

`goal` is `{text, state: active | paused | done | blocked, turns, maxTurns, inTurn?, reason?, setAt, endedAt?}` and is also the field `goal`
of the conversation's meta. Every change emits `sessionMetaChanged`. A phone may pause and remove; set and resume are refused for it.

## 40. The masked secret request (v0.0.4, `secret-request.md`)

| Route | Body | Answer |
|---|---|---|
| POST `/api/secret-request/:id` | the value itself as raw bytes (text, 6 characters to 4096 bytes, no NUL) | `{ok: true}`; 400 and 404 with fixed words, never the body |
| DELETE `/api/secret-request/:id` | none | 204: the card is dismissed; 404 |
| GET `/api/agent-secrets` | | `{secrets: [{name, ref}]}`, never a value |
| DELETE `/api/agent-secrets/:name` | none | 204; 404 |

The card is the event `secretRequest {sessionId, id, name, reason, replace, state: asked | closed}`; it carries no value and is not sent
to a paired phone. A phone never gets the two `secret-request` routes; its delete of a stored secret needs a Step-up.
