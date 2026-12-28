# Spec: remote access, the Android app (v0.0.4)

Status: planned for v0.0.4, nothing built. The daemon and the Gateway are `remote.md`; read its sections 5, 7, 8 and 9 first, they hold the wire formats and the
security rules. This file: what the app is, what it keeps, voice, push, updates, and where every view of the web UI has its place.

## 1. What it is

- Android, **Kotlin and Compose, fully native**. No web frame, not as a stopgap either. The one exception is a widget of a conversation, whose content *is* HTML (section 5.3).
- Minimum **Android 13 (API 33)**, target SDK 36. The app lives in its own repository, `KAgent-android`; application id `si.system.interface.agent` (debug: `si.system.interface.agent.debug`), the
  name the phone and Play know it by. Its check is that repository's `scripts/check.sh`: build, lint and unit tests with no device and no network. KAgent's gate has no `android` step.
- It serves **one owner and one machine**. A second pairing replaces the first, after "This removes the pairing with <name>".
- It is a client of the API that exists: no route is added for a view. The routes made for the app are push, attention and Step-up (`api.md` section 34) and `/gateway/*` (section 6).
- The look and the words follow `brand.md` and the web UI: the same names, the same sentences, the same order of actions.
- Reachable from outside: only the launcher activity is exported. No intent filter takes a link, no content provider, no exported receiver but what Firebase needs.

## 2. What the phone keeps

| Kept | Where |
|---|---|
| the pairing: machine id and name, device id, client certificate, the Gateway's address, port and fingerprint | the app's private storage |
| the device key and the Step-up key | the hardware keystore, never exportable (`remote.md` 7.3, 9.5) |
| the app's settings: theme, text size, notifications on or off, haptics | the app's private storage |

**Nothing else**: no conversation, card, alert, ticket, picture, draft, search or voice is written to storage. The HTTP and image caches are in memory only. The place to come back to is in the system's saved instance state, as a route with an id, never as content. Firebase's
library keeps its own installation id; a downloaded APK lies in the cache folder until it was installed or refused, then it is deleted.

- `android:allowBackup="false"` and extraction rules that exclude everything, for cloud backup and device transfer alike.
- **The app follows the phone's lock (D17)**: no unlock of its own, no PIN, no timeout. When the phone locks the app drops its connections within 5 s (a voice call: section 3). The device key has
  `setUnlockedDeviceRequired(true)`: a locked phone can make no connection. A Step-up still asks every time.
- **Screenshots are allowed (D18)**: `FLAG_SECURE` is set nowhere, the preview in the recent apps included.
- Logs hold no address, id, content or header; a release build logs warnings and errors only.
- "Remove this phone" in the app: it revokes itself (`remote.md` 10.1), then deletes the pairing and both keys. Without a connection it deletes them all the same and says "Revoke this phone at the machine too."

## 3. Connecting, and voice

### 3.1 First start and connection states

"Pair this phone" -> the camera -> the QR code (`remote.md` 7.3). The camera permission is asked there and used for nothing else but a picture the owner takes for a message.

| Situation | Sentence |
|---|---|
| not a pairing code of KAgent | "This is not a KAgent pairing code." |
| `t` has passed, `no_code` | "This code has expired. Make a new one at the machine." |
| `wrong_code`, `wrong_key` | "The machine did not accept this code. Make a new one." |
| `locked` | "Pairing was stopped after too many wrong codes. Make a new code at the machine." |
| the pairing address does not answer | "Cannot reach <address>. A phone is paired in your home network: is the Wi-Fi on?" |
| another fingerprint, while pairing or later | "This is not the KAgent you paired with: its certificate is another one. Nothing was sent. If you changed the certificate, pair again." |
| no screen lock | "Set a screen lock first: KAgent asks for it before dangerous actions." |
| keys not in hardware | "This phone has no hardware key store that KAgent can use." |
| the handshake is refused after pairing | "This phone was removed. Pair it again at the machine." |
| the Gateway does not answer | "Connection lost. Trying again..." with the time of the last contact |
| 503 `daemon_unreachable` | "The Gateway answers, KAgent does not." |

A lost connection is tried again after 1 s, doubling to 15 s, and at once when the network changes or the app comes to the front. Every view then reads its data again. A turn that runs goes on without the app and is shown again where it is: the app reads
the session and joins `/ws`. A write is never sent twice by itself: after a break in the middle of one the app reads the state and says what is known.

### 3.2 Voice

Voice is the last view to be built. The phone is the "page" of `/live` (`api.md` section 5): its microphone and speaker, live and pipeline voice alike.

- **The desktop's microphone is never opened by a Remote session**: `voice.audio = daemon` is ignored for a remote `/live`, and `/api/voice/start` is refused (`remote.md` 6.4). `voice.pauseMedia` does nothing for it. One voice session at a time: a call beside any other voice session is "busy" (`remote.md` 6.6).
- The desktop's lock does not count for a remote voice session (the rule of `voice.md` 15.3 protects a microphone near the desktop); the phone's lock takes its place. The `screen` tool still refuses while the desktop is locked.
- The microphone rules of `voice-audio.md` section 4, on the phone: only the owner's tap opens it; a waveform and "KAgent is listening" are on the screen all the time; one tap stops it, at once; nothing is recorded to storage. In the background it records only during a call the owner started, with
  a foreground service of the type microphone and a notification that stays, with Stop. **When the phone locks, the call ends.** Another app taking the audio (a phone call) ends it too.
- Consent by voice is unchanged for ordinary questions. A card that needs a Step-up is never answered by a spoken yes, in `full` too: the card comes up with the fingerprint prompt (`remote.md` 9.4).

### 3.3 Test vectors of the pairing and of the Step-up

`docs/specs/remote-vectors.json` holds one whole pairing (`remote.md` 7.1 and 7.3) and two whole Step-ups (`remote.md` 9) from inputs that never change. The app's unit tests make the same values and compare. A test of the daemon (`remote::tests_vectors`) fails when the file and the code disagree;
after a change of the protocol it writes the file again (its head says how), and the app changes with it.

| Field | What | The app's test |
|---|---|---|
| `about` | what the file is | |
| `inputs.machine`, `inputs.fingerprint`, `inputs.code` | `m`, `f` and `c` of the QR code; the fingerprint is 32 made-up bytes in base64url | |
| `inputs.name` | the phone's name, with a letter outside ASCII | |
| `inputs.testOnlyDevicePrivateKeyPkcs8`, `inputs.testOnlyStepUpPrivateKeyPkcs8` | the two private keys, PKCS#8 DER in base64url without padding. **Test keys: they are public, and no code outside a test reads them** | loads them with `KeyFactory` in the place of the keystore |
| `qrPayload` | the text of the QR code, byte for byte (`t` is 2027-01-01T00:00:00Z) | reads every field of it; with a clock after `t` it is expired |
| `statement` | the text that is proved and signed, UTF-8, each line ended by `\n`, the last one too | equal to its own |
| `request` | the body of `POST /pair`; the order of the fields does not matter | the same fields, no other |
| `request.deviceKey`, `request.stepUpKey` | the public keys: SubjectPublicKeyInfo (`PublicKey.getEncoded()`), 91 bytes, base64url without padding, 122 characters | equal to its own |
| `request.proof` | HMAC-SHA256 of the statement, the key is the ASCII text of the code; base64url without padding, 43 characters | equal to its own |
| `request.deviceSig`, `request.stepUpSig` | ECDSA P-256 with SHA-256 over the statement, ASN.1 DER, base64url without padding | verified with the public keys; its own differ each time, because ECDSA takes a random number |
| `stepUp.inputs` | `machine`, `device`, `nonce`, `askedAt`, and the two public keys (those of `request` above); the private keys are those of `inputs` | |
| `stepUp.headerName` | the name of the header, in lower case (names are the same in any case) | sends this one |
| `stepUp.request`, `stepUp.approval` | one whole Step-up of a request, one of an approval (`remote.md` 9.3 to 9.5) | |
| ... `.ask` | the body of `POST /api/remote/step-up/challenge` | equal to its own, field for field |
| ... `.answer` | what the daemon answers: `challengeId`, `content`, `statement`, `expiresAt` (RFC 3339) | reads it; builds the statement from its own values with the nonce and the expiry of this one: equal, byte for byte |
| ... `.digest` | SHA-256 in lower case hex of the UTF-8 bytes of `send.body` (a request) or of `answer.content` (an approval) | equal to its own |
| ... `.signature` | ECDSA P-256 with SHA-256 over the statement by the Step-up key, DER, base64url without padding | verified with `inputs.stepUpKey` |
| ... `.header` | the value of the header | equal to its own when it is given this signature |
| ... `.send` | `method`, `target` and `body` (its exact text) of the request that is sent with the header | sends these bytes |
| `stepUp.refused[]` | `what` is wrong, `of` which of the two, `change`: the parts of `send`, the `header`, or the card's `content` as it waits now that are other than there, `code`: what the daemon answers | shows the sentence of `remote.md` 9.5 for the code; with a changed `content` or `statement` in the answer it stops before the prompt |

## 4. Push

### 4.1 The wake-up

The daemon sends it to Firebase Cloud Messaging (HTTP v1) with the owner's own Firebase project. The whole body, for every reason the same bytes but the address:

```json
{"message": {"token": "<push address>", "data": {"wake": "1"}, "android": {"priority": "HIGH", "ttl": "3600s", "collapse_key": "wake"}}}
```

No title, text, count, id, kind or machine name; a test compares the body with this one. At most one per device in 10 s, and none while that device has an open `/ws`. An answer that says the address is not registered (404) removes it. Any other failure is tried 3 times (2, 10, 60 s), then one audit
line and a sentence on the settings page.

The field names above are written from memory of Google's documentation, **not verified**: ticket 11 reads the page "Send a message using FCM HTTP v1" first and corrects this section if it differs. What may not change is that no content is in it.

### 4.2 Credential and push address

- **The credential** is the project's service account file (JSON), pasted in the window (`PUT /api/remote/push/credential`, 16 KB at most; checked for its shape: `type`, `project_id` equal to `push.projectId`, `client_email`, `private_key`). Kept in the keyring (`app=kagent, kind=remote-push, id=fcm`), else
  `<config>/remote-push.secret` (0600, on the credential list of `hooks/protect.rs`). Never returned, never given to the Gateway or the phone. The access token made from it lives in memory. It is sent only to the two fixed hosts `oauth2.googleapis.com` and `fcm.googleapis.com`; the file's own `token_uri` is ignored.
- **The client values** (`push.projectId` and three more) are in the settings; the app reads them with `GET /api/remote/push` and starts Firebase with them. So the repository and the APK hold no Firebase file.
- **The push address** is what Firebase gave the app: `PUT /api/remote/push/address {address}`, stored with the device in `remote-devices.json` (`push: {address, at}`), in no answer. The device is the one of the request; it cannot name another. It goes with a revoke and with "notifications off".
- **No credential, or push off**: nothing is sent, the rest works as before, and the app says in its settings "Notifications are off: they are set up at the machine, in Settings -> Remote access."

### 4.3 What raises one

| Reason | To | When |
|---|---|---|
| a waiting approval: a card (also a plan, a question, a spend card), a run that waits for its plan, its checks or the owner | every Paired device | it has waited 5 s |
| an alert | every Paired device | severity `review` or `high`, by the rules and quiet hours of `alerts.md` section 1; `info` never |
| a long turn ended | the device that started it | it took at least `push.longTurnSec` and was not stopped by the owner |

The daemon keeps for each device, in memory, the last 50 of these as attention items `{id, kind: "approval"|"alert"|"turn"|"run", target, sessionId?, title, at}`. `GET /api/remote/attention` gives those that still hold (an answered card is gone), `POST /api/remote/attention/seen {ids}` drops them.

### 4.4 On the phone

- **Phone unlocked**: the app wakes, asks `GET /api/remote/attention` over the Gateway and shows one notification per item, with its title.
- **Phone locked**: no connection is possible and none is tried. One notification: **"KAgent needs you"**. It opens `attention`: after the unlock the app fetches the items and opens the only one, or their list.
- The lock screen shows only "KAgent needs you" in both cases (`VISIBILITY_PRIVATE` with that text as the public version). When the fetch fails or takes over 10 s the same general text is shown. A wake-up always shows something.
- No notification has a button that allows anything. A tap opens the item, where the card and the Step-up are.
- An item that was answered elsewhere: the app says "This was already answered." and shows the conversation.

**Deep links** are the app's own: `kagent-app://approval/<requestId>`, `alert/<id>`, `chat/<sessionId>`, `run/<id>`, `attention`. They travel only inside an explicit `PendingIntent` to the app's own, not exported activity; ids are checked against `[A-Za-z0-9_.:-]{1,128}`. Another app or a web page
cannot open one.

## 5. The views

### 5.1 Navigation

One table for tickets 08 to 23: every view of `web/src/nav.ts` and every page of `web/src/settings/registry.ts` has its place. Ticket 26 checks it against the two files. "The same" means: all that the web view shows and does, with its words.

The bar at the bottom: **Chat, Tickets, Runs, Alerts, More**. "More" lists the other views in the order of the web UI, then Settings. The connection state is above every view; the todo list, the plan, running subagents and the approval cards are sheets over the chat.

| Web view (`nav.ts`) | Source | In the app | Ticket |
|---|---|---|---|
| `chat` | `views/Chat.tsx`, `components/` | Chat: conversations (folders, pin, archive, search), one conversation, the composer | 08 |
| chat, the rest | `components/` (images, artifacts, chooser, usage and context rings, spend card, fork, todo, plan, agents, media jobs, widgets) | inside the conversation | 12 |
| approval cards | `components/Approvals.tsx`, `PlanCard.tsx`, `SpendCard.tsx` | a sheet over every view, with Step-up | 09 |
| `voice` | `views/Voice.tsx`, `voice/` | More -> Voice, and a button in the composer | 23 |
| `tasks` | `views/Tasks.tsx`, `views/tasks/` | More -> Tasks | 15 |
| `tickets` | `views/Tickets/` | Tickets: list, board, detail, desk, review, Jira mirror | 13 |
| `time` | `views/Time/` | More -> Time: day, month, review, Jira day | 16 |
| `runs` | `views/runs/` with `compare/` | Runs: overview, plan, findings, checks, changes, budget, compare | 14 |
| `alerts`, tab Alerts | `views/Alerts.tsx` | Alerts | 10 |
| `alerts`, tab Markets | `views/markets/` | Alerts -> Markets | 19 |
| `changes` | `views/Changes.tsx`, `components/diff/` | More -> Changes, with the diff view | 15 |
| `security` | `views/Security.tsx` | More -> Security | 17 |
| `network` | `views/Network.tsx`, `views/network/` | More -> Network | 17 |
| `system`: Overview with Footprint, Health check, Disk | `views/System.tsx`, `Footprint.tsx`, `Health.tsx`, `Disk.tsx` | More -> System, the same tabs | 18 |
| `settings` | `settings/` | More -> Settings, below | 20 to 22 |
| notices | `components/Toasts.tsx` | a message at the top of any view | 10 |
| tracker chip, screen watch chip, voice chip | `components/TrackerChip.tsx`, `WatchChip.tsx`, `VoiceChip.tsx` | on Time (16), Chat (12), Voice (23) | 12, 16, 23 |
| the Overlay, the desktop widget layout, the title bar | `views/Overlay.tsx`, `components/WinBar.tsx` | **out**: they are the desktop's | - |

### 5.2 Settings pages

| Page (`registry.ts` id) | Ticket | Note |
|---|---|---|
| `models`, `local-models`, `usage` | 20 | with providers, credentials, routes, spend, the model library, OCR's card on `local-models` |
| `tools`, `skills`, `memory`, `agents`, `coders`, `workflows`, `hooks`, `mcp`, `outside-agents`, `projects`, `project-rules` | 21 | `tools` holds the allow list. A new MCP sign-in: "at the machine only" |
| `voice`, `telegram`, `calendar`, `browser`, `web`, `time-tracker`, `training`, `import`, `whats-new`, `desktop` | 22 | `browser` with the extension: its pairing and the calendar's Connect "at the machine only"; the screen watch, OCR's vision and window cards where the web UI has them |
| `general`, `appearance`, `home-assistant`, `watchers`, `network`, `markets`, `tasks`, `about` | 22 | named by no ticket; they belong to "the rest". `appearance` changes the desktop's look; the app's own theme is under "This phone" |
| `remote` (new, group Connections, title "Remote access") | 04 in the web UI, 22 in the app | in the app: the mode, the address and the Paired devices with **Revoke**; everything else is read-only with the sentence "at the machine only" |
| "This phone" (the app's own) | 07, 11, 24 | theme, notifications, version and update, "Remove this phone" |

A page asks for a Step-up when the daemon says so (`remote.md` 9.3). The app sends one `PUT /api/settings` for one Save, so one Save is one fingerprint. A secret typed on the phone is sent once and kept nowhere.

Each view has the states loading, empty, error and "connection lost". Markdown and code are drawn natively; links open in the phone's browser after a tap, `http` and `https` only. Text from tools, pages, the router and other programs is shown as text.

### 5.3 Widgets of a conversation

The fragment of `GET /api/widgets/:session/:id` is shown inside its message in a locked-down `WebView`, made for that one fragment:

- `loadDataWithBaseURL(null, ...)`: an opaque origin. The page around it, with the theme and the same content security policy, is that of `widgets.md` section 2 (`default-src 'none'`, `connect-src 'none'`).
- JavaScript on (the fragment needs it), and **no** `addJavascriptInterface`, no message channel, no file or content access, no DOM storage, no cookies, no geolocation, no windows; `setBlockNetworkLoads(true)`, `shouldInterceptRequest` answers every request with an empty 403, and every navigation is refused.
- The height is set by the app: at most 480 dp, scrolling inside. The WebView never gets the certificate, an address of the Gateway or a ticket, and it is destroyed with its message.

A test loads a fragment that tries `fetch`, an image, a form, a link and `window.open`, and sees no request.

## 6. Versions and the APK

| Route (Paired devices only, answered by the Gateway) | Answer |
|---|---|
| GET `/gateway/health` | `{"ok": true}`, nothing else. A stranger does not get this far |
| GET `/gateway/version` | `{commit, daemonVersion, minApp, apk: {versionCode, versionName, bytes, sha256, signerSha256} \| null}` |
| GET `/gateway/apk` | the file, `application/vnd.android.package-archive`, `Range` allowed; 404 `not_found` without one |

The exact answers, headers and limits of the two are in `remote.md` section 8.5. Built there: both routes. Not built yet: the 426 below and everything of the app.

- **Handshake**: the app sends `X-KAgent-App: <versionCode>` with every request (the Gateway reads it and does not forward it) and reads `/gateway/version` at each connection. `minApp` is a constant of the Gateway, raised when an older app would break. Below it, or without the header, every route but `/gateway/*` and
  `DELETE /api/remote/devices/:id` answers 426 `app_too_old`, and the app shows only "This app is too old for your KAgent" with the update. A newer app than the Gateway works and says "KAgent on the machine is older than this app" on "This phone".
- **The file**: `scripts/install.sh --with-apk <file>` puts it into the release as `apk/kagent.apk` with `apk/kagent.json` (`{versionCode, versionName, commit, bytes, sha256, signerSha256}`, made by `scripts/describe-apk.py`). It is refused unless `commit` is the release's commit. The Gateway checks commit, size and hash at its start and otherwise offers nothing (`apk: null`) with a line in the log.
- **Signing** is the owner's: a release APK is built from a pushed commit and signed with the owner's key, which is never in the repository, in a script or on a command line. Agents build unsigned debug APKs for tests, with another application id suffix (`.debug`). The owner's commands: `remote.md` section 14.1. Every published APK needs a higher `versionCode`.
- **The app checks before it offers the install**: the SHA-256 is that of `/gateway/version`; the package name is its own; the version code is higher than its own; the signing certificate is **the same as its own** (`GET_SIGNING_CERTIFICATES`). Any miss: the file is deleted and "The update was refused: <it is damaged|it is not signed with the
  key of this app|it is not newer>." Then Android's own installer asks the owner; the app installs nothing by itself.
- The first install is by hand (a cable or a file), from the owner's own build.

## 7. Order, and what only the owner can verify

07 pair and connect, 08 chat and the frame, 09 approvals; then the views in parallel; 11 push; 24 the APK; 23 voice **last of the views**. Before the first use every row of section 5 is built (ticket 26).

Not verifiable by an agent: a real phone (StrongBox, the prompt, a locked screen, `setUnlockedDeviceRequired` on that model), real Firebase, real audio, the signed APK and its update.
