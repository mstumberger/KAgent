# Spec: remote access, the daemon and the Gateway (v0.0.4)

Status: planned for v0.0.4, being built part by part. The phone's side (the app, push, the views) is `remote-app.md`. The words are in `GLOSSARY.md`: Gateway,
Paired device, Remote session, Step-up, Gateway key. A "pairing code" is never called a ticket; a "Remote session" is never called a session alone.

**This is security work.** Remote access can lead to root on this machine. Three rules hold everywhere below:

1. What is refused is refused where it would run, not only hidden in a page.
2. When a condition fails or cannot be read, the answer is no. There is never a weaker mode, a retry without a check, or a default yes.
3. What comes from the network, from the phone and from a tool's output is data. Secrets are in no answer, log line, audit line or test output,
   except the two places named in sections 6.1 and 7.1.

## 1. Overview

The owner uses all of KAgent from his Android phone. The daemon stays on `127.0.0.1:7878` and is changed in no other mode of use: with remote access
off (the default) nothing listens, no route answers differently and no file is made.

| Part | What it is |
|---|---|
| daemon (`kagentd`) | Stays on loopback. Holds the truth: the Paired devices, the Gateway key's hash, the pairing code, the Step-up check, the audit log |
| Gateway (`kagent-gateway`) | A separate program (a crate of the workspace, `crates/kagent-gateway`), run as the owner, never root. The only thing with a network listener. Does TLS, lets in Paired devices only, passes their requests on. Starts no program and serves no page: the browser UI stays local |
| app | A native Android app, `remote-app.md` |
| relay (optional, the owner's) | Something that forwards TCP or VPN packets untouched (section 5.5). It never sees plain text |

```mermaid
flowchart LR
  subgraph phone [Phone]
    app[KAgent app<br/>device key and Step-up key<br/>in the hardware keystore]
  end
  relay([optional relay<br/>TCP or VPN packets only])
  subgraph machine [The owner's machine]
    gw[kagent-gateway<br/>mutual TLS, limits]
    d[kagentd<br/>127.0.0.1:7878<br/>devices, Step-up check, audit]
    w[KAgent's window<br/>mode, pairing, Gateway key]
  end
  app -- "TLS 1.3, client certificate" --> gw
  app -. outside home .-> relay -.-> gw
  gw -- "Gateway key + device id" --> d
  w -- "owner's token" --> d
  d -- "empty wake-up" --> fcm[(Firebase)] -.-> app
```

Shared code: the settings type, the address classes and the mode check of section 4 are one pure module, `kagent_core::remote`, used by the daemon
(when a setting is saved) and by the Gateway (when it starts), so both say the same sentence.

## 2. Threats, and what stops each

| Threat | What stops it | Section |
|---|---|---|
| A stranger at the public address | The TLS handshake needs the certificate of a Paired device: without it no route code runs. TLS 1.3 only, no resumption. Handshake limits per source. The pairing listener is on a private address, open 120 s at a time, and needs a 160-bit code | 5, 7, 8.4 |
| A stolen **unlocked** phone | It can do what the window can, except root, destructive and protected-settings actions: those need a fresh fingerprint or device PIN that signs exactly that request (Step-up). It cannot pair, change the mode or read the Gateway key. The owner revokes it at the machine or from another Paired device; its turns stop. What stays possible until then is in section 15.2 | 6.4, 9, 10 |
| A stolen **locked** phone | The device key works only while the phone is unlocked, so no Remote session starts. The lock screen shows only "KAgent needs you". The phone stores the pairing and the app's settings, no content | 8.1, `remote-app.md` 2, 4 |
| A compromised relay | It forwards TLS it cannot open: the app accepts one public key only, the Gateway accepts Paired devices only. It can drop or delay, nothing else | 5.4, 5.5 |
| A wrong Gateway (another program at the address) | The app pins the Gateway's public key from the QR code and closes on any other. The daemon takes only the Gateway key it issued | 5.4, 6 |
| A compromised Gateway | It can do what an unlocked phone can and can name any Paired device, so ordinary requests are lost to it. It **cannot** give a Step-up (checked in the daemon, against a key it cannot swap at pairing), pair a device, change remote access or get the owner's token. One click revokes the Gateway key | 6, 7.3, 9 |
| A malicious page or tool output that steers the agent | No tool reaches remote access: the section is protected, the files are credentials, the shell asks or refuses, the desktop tools do not click KAgent's window and see no screen while a pairing code is up. Text is never an answer to a card or a Step-up | 3.3, 7.6 |
| A program that runs as the owner | Not stopped, as today (`token-guard.md` section 5): it can read `<config>/token`. Remote access adds no new way in for it and does not claim to close that one | 15.2 |

## 3. Settings: `settings.remote`

### 3.1 The keys

A typed section (`deny_unknown_fields`, camelCase), PROTECTED (`remote` in `PROTECTED_KEYS`, `settings_tool/keys.rs`). Not one environment variable.

| Key | Type | Default | Rule |
|---|---|---|---|
| `mode` | `off`, `lan`, `vpn`, `public` | `off` | section 4 |
| `address` | string | `""` | the IP address (never a name) the Gateway listens on; needed in every mode but `off` |
| `port` | integer | 7443 | 1024 to 65535; not the daemon's port, not `pairingPort` |
| `advertise` | string | `""` | the name or IP address the phone connects to; empty: `address`. At most 253 characters, letters, digits, `.`, `-`, `:`. Only written into the QR code. Needed when `address` is `0.0.0.0` or `::` |
| `pairingAddress` | string | `""` | where the pairing listener opens; empty: `address` in `lan`, none in `vpn` and `public`. In every mode a private address of section 4.2 (never carrier-shared). None: "Pair a phone" is refused with the sentence of section 7.2 |
| `pairingPort` | integer | 7444 | 1024 to 65535, not `port`, not the daemon's port |
| `publicAcknowledgement` | string | `""` | must be exactly `I understand that anyone on the internet can reach this Gateway` for `public`; ignored in other modes |
| `certFile`, `keyFile` | string | `""` | the owner's own certificate and key: absolute paths, both or none (section 5.2) |
| `push.enabled` | boolean | false | `remote-app.md` section 4; refused while the four values below or the credential are missing |
| `push.projectId`, `push.applicationId`, `push.apiKey`, `push.senderId` | string | `""` | the Firebase project's client values (not secrets); at most 200 printable characters |
| `push.longTurnSec` | integer | 60 | 10 to 3600: a turn at least this long tells the phone when it ends |

Limits of sections 7 to 9 are constants in code, not settings: nobody can loosen them by a patch. At most **10** Paired devices.

### 3.2 Who may change them

Only the owner's window at the machine, by `PUT /api/remote/settings` (a partial body, answered with the view of section 6.5): the owner's bearer token **and** KAgent's
own `Origin` (`from_the_window`, as the Jira log route; else 403 `not_the_window`).

- `PUT /api/settings` refuses a body with the key `remote` whoever asks: 400 `invalid_input` "remote access is changed in Settings -> Remote access".
- The Gateway key gets 403 `machine_only` on it (section 6.4). An agent token gets 403, as on every owner route.
- The daemon runs the check of section 4 before it saves: 400 with the same sentence the Gateway would print; nothing is saved.
- After a save the daemon applies it with fixed argument lists: `systemctl --user enable kagent-gateway.service` and `restart` for a mode, `disable --now`
  for `off`. Not under `KAGENT_HOME` (as `startup_unit.rs`). A failure is shown with systemd's exit status; the setting stays saved, and saving the same again tries again.
- A save that changes anything the Gateway reads (all but `push`) closes the control connection and every remote socket first, so nobody is in until the Gateway stands with the new settings. A save of `push` alone leaves it alone.
- A section in the file that cannot be read counts as the defaults for the patch: the owner repairs it from the page.
- A `mode` other than `off` needs an issued Gateway key: the window issues one in the same click when there is none (section 6.1). Without one the save is 400 with the sentence of status 22, which the daemon says only when everything else passed; on that sentence the page issues the key and saves again, so a save that is refused for another reason issues no key.
- The page sends the acknowledgement as the owner typed it and never fills it in. A save of a mode other than `public` sends it empty, so returning to `public` needs it typed again.

### 3.3 The agent cannot reach it

| Way | Refusal |
|---|---|
| the `settings` tool | `remote` and all under it: refused for `set` as every protected key; `get` shows `mode` only |
| `/api/agent/*`, MCP, Telegram, tasks, workflows, subagents | no route and no tool touches it; a test walks the registry as `agent_api/allow.rs` does |
| `read_file`, `search_files` | `<config>/gateway/`, `<config>/gateway-key.json`, `<config>/remote-devices.json` and the owner's own `keyFile` join the credentials of `hooks/protect.rs` (refused in every mode) |
| `write_file`, `edit_file` | the same files, the owner's own `certFile`, and `~/.config/systemd/user/kagent-gateway.service` with every drop-in folder that applies to it, are protected files: destructive, a card every time |
| `shell`, `terminal`, `input` | a command that reads or names one of these files is refused in every mode, as `<config>/token` is (`token-guard.md` section 2), and so is a call to port 7443, 7444 or the ports now set, on this machine, any private address or an address the settings name, as one to 7878 is. A command that names the program `kagent-gateway` or its unit is marked destructive (a card in every mode, never remembered, no allow-list entry) |
| `systemd` tool on `kagent-gateway.service` | refused: "remote access is the owner's, in Settings -> Remote access" |
| `input`, `message`, `terminal` | do not click or type into KAgent's window (`time-tracker.md` 13.7.1). While a pairing code is in force the daemon counts it as an open confirmation there |
| `screen`, screen watch, "look at my screen" | refused while a pairing code is in force: "a pairing code is on the screen" |

## 4. The modes

`off`: nothing starts. `lan`: the phone is in the home network. `vpn`: the phone comes through a VPN the owner runs (at this machine or at his router).
`public`: the port is reachable from the internet. There is **no loopback mode**.

### 4.1 The rules

1. The Gateway listens on exactly one address and port, `address:port`, plus the pairing listener while a code is in force. IPv6 sockets are v6-only.
2. `lan` and `vpn` take private addresses only. `0.0.0.0` and `::` are refused outside `public`.
3. `public` takes any address of the classes below but loopback, link-local and "other", and only with the acknowledgement value.
4. In `lan` and `vpn` a connection whose **source** address is not of a class the mode takes for `address` is closed before TLS and counted (a forgotten port forward on the
   router then opens nothing).
5. A mode whose condition fails ends the program with a status that is not zero and one sentence. It never tries another mode, address or port.

### 4.2 Address classes (`remote::classify`)

An IPv4-mapped IPv6 address (`::ffff:a.b.c.d`) is judged as its IPv4 address; a zone (`%eth0`) is refused as "not an IP address".

| Class | Ranges |
|---|---|
| wildcard | `0.0.0.0`, `::` |
| loopback | `127.0.0.0/8`, `::1` |
| private | `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `fc00::/7` |
| carrier-shared | `100.64.0.0/10` (used by some VPNs) |
| link-local | `169.254.0.0/16`, `fe80::/10` |
| other | the rest of `0.0.0.0/8`, multicast (`224.0.0.0/4`, `ff00::/8`), `240.0.0.0/4` with broadcast, `fec0::/10` |
| global | everything else |

### 4.3 The table for the unit tests

"ok" or the exit status. `public` without the acknowledgement value is 18 in every row that would be "ok".

| `address` | off | lan | vpn | public |
|---|---|---|---|---|
| empty | 0 | 11 | 11 | 11 |
| not an IP address, or a zone | 0 | 12 | 12 | 12 |
| wildcard | 0 | 13 | 13 | ok (needs `advertise`, else 11) |
| loopback | 0 | 14 | 14 | 14 |
| link-local, other | 0 | 15 | 15 | 15 |
| private | 0 | ok | ok | ok |
| carrier-shared | 0 | 17 | ok | ok |
| global | 0 | 16 | 16 | ok |

Under `KAGENT_HOME` only (a throwaway daemon in a test), loopback is taken as private; the same rule as `KAGENT_PORT`. An empty `KAGENT_HOME` is none. A test proves that without
`KAGENT_HOME` it is 14.

### 4.4 Start refusals

Checked in this order; the first that fails is printed on standard error (one line, `kagent-gateway: <sentence>`) and is the exit status. `<...>` is filled in; what comes from the settings or a
file name is shown without control characters and cut at 200 characters, so it stays one line.

| Status | Sentence |
|---|---|
| 25 | `refused: the Gateway never runs as root. Start it as the owner.` |
| 10 | `refused: the remote-access settings cannot be read: <reason>.` (missing file, bad JSON, unknown key, value out of range) |
| 0 | `Remote access is off: nothing was started.` |
| 11 | `refused: mode <mode> needs an address: set it in Settings -> Remote access.` (with a wildcard: `... needs the address the phone connects to: ...`) |
| 12 | `refused: "<address>" is not an IP address.` |
| 13 | `refused: <address> means every network of this machine. Mode <mode> listens on one private address only.` |
| 14 | `refused: <address> is this machine itself: no phone can reach it.` |
| 15 | `refused: <address> is not an address the Gateway can use.` |
| 16 | `refused: <address> is a public address. Mode <mode> takes private addresses only.` |
| 17 | `refused: <address> is a shared carrier or VPN address. Mode lan does not take it; mode vpn does.` |
| 18 | `refused: mode public needs the acknowledgement: publicAcknowledgement is missing or not the exact sentence.` |
| 19 | `refused: port <port> is already used by <the daemon\|pairing> in the settings.` |
| 27 | `refused: the pairing address <address> is not a private address.` |
| 20 | `refused: the certificate files cannot be used: <reason>.` (section 5.2) |
| 21 | `refused: <path> is not safe: <a link\|not owned by you\|readable by others\|not a plain file>.` (`<config>/gateway/` and any file in it) |
| 22 | `refused: there is no Gateway key: issue one in Settings -> Remote access.` |
| 26 | `refused: KAgent does not answer on 127.0.0.1:<port>.` (after 60 s of trying; no listener was open) |
| 24 | `refused: KAgent does not accept this Gateway key: issue a new one in Settings -> Remote access.` |
| 23 | `refused: cannot listen on <address>:<port>: <reason>.` |

The network listener opens last, after the daemon took the Gateway key and gave the device list. The daemon shows the last status and sentence in the window (from
`systemctl --user show`, `ExecMainStatus`, and the table; never the journal's text).

### 4.5 The public warning

Logged at level `warn` at **every** start in mode `public`, before the listener opens, written to the audit log (section 13) and shown on the settings page for as long as
the mode is on:

> WARNING: remote access is PUBLIC. Anyone on the internet can reach this Gateway at <address>:<port>. A single bug in it, in its TLS library or in
> KAgent is enough to hand this machine to a stranger. The address of your home is exposed to everyone who looks. Use mode vpn unless you have no other way.

## 5. TLS

### 5.1 Versions and what is off

TLS 1.3 only, with `rustls` (already in the tree) and its default TLS 1.3 suites (AES-256-GCM, AES-128-GCM, ChaCha20-Poly1305), ALPN `http/1.1`. No early data, no session tickets and no
resumption: every connection runs the full check of the client certificate, so a revoked device cannot resume. Plain HTTP is never answered: bytes that are no TLS
hello close the connection with no reply. New crates of the Gateway: `tokio-rustls` (in the lock file already), `rcgen` (makes the certificates) and `x509-parser` (reads the
dates and the public key of one that is there; ticket 05 reads a client certificate's subject with it).

### 5.2 The Gateway's own certificate, or the owner's

- **Own (default)**: made at the first start: ECDSA P-256, self-signed, subject `CN=KAgent Gateway`, valid 10 years. At a start with under 30 days left a new certificate is made
  **with the same key**. A lost or deleted key means a new one: every phone must be paired again, and the page says so. A key file that is there but
  **damaged** is refused with 20 (`<path> is damaged: put it back, or delete it and pair every phone again`), never replaced: a new key would unpair every phone unasked. This one is judged after 21,
  because the file must be safe before it is read. A certificate that is damaged or of another key is made again. Nothing is written before every check up to 22 has passed.
- **The owner's** (`certFile`, `keyFile`): PEM, a chain with the leaf first. Refused (status 20) with the reason: `only one of the two files is set`, `<path> cannot be read`,
  `<path> is a link`, `<path> holds no certificate`, `<path> holds no private key` (a key with a passphrase too), `the key file is readable by others` (mode and 0o077), `the key does not belong to the certificate`, `the certificate has expired`, `the key type is not supported` (ECDSA P-256 and P-384, Ed25519 and RSA from 2048 are).
  Read at the start only. A renewal must **keep the key**, else the phones refuse it (5.4).

### 5.3 The device certificate authority

A second key pair the Gateway makes at its first start (P-256, `CN=KAgent device CA`, 10 years). It signs client certificates and nothing else, and no other authority is ever
accepted for them. Its files are kept, made again and refused as `tls.key` and `tls.crt` are (5.2), also when the owner brings his own certificate. A client certificate: subject `CN=<device id>`, the phone's public key, extended key usage client authentication only, a random 128-bit serial, valid 10 years. It ends by revoke, not by its date.

Files, all in `<config>/gateway/` (0700; each file 0600, written atomically, never through a link): `tls.key`, `tls.crt`, `device-ca.key`, `device-ca.crt`, `gateway-key.secret` (section 6.1).

### 5.4 Who accepts whom

**The Gateway accepts a client** when all of these hold, else the handshake fails and no HTTP is read:
1. a client certificate was sent, signed by the device authority, in its dates, for client authentication;
2. its **public key** is the `tlsKey` of a device in the list the daemon gave (section 6.3), and its subject is that device's id;
3. that device is not revoked.

The same is asked once more after the handshake and at every new list: a device that is no longer let in loses its open connections at once. A certificate has one name and no chain, and the Gateway does not name its authority to a client.

With TLS 1.3 the phone may learn of the refusal at its first read: the app treats a certificate alert there as a refused handshake.

**The app accepts a Gateway** when the SHA-256 of the certificate's SubjectPublicKeyInfo is the fingerprint of the QR code. Nothing else counts: no system authority, no host name, no date.
"Certificate fingerprint" in this feature always means this value, base64url without padding (43 characters).

### 5.5 Proxies

- **Pass-through works**: anything that forwards the TCP bytes or the packets unchanged (a router's port forward, a VPN, a relay's TCP forward). It sees addresses and sizes, no content.
  The Gateway then sees the relay's address as the source: section 8.4 is made for that.
- **A TLS-terminating proxy is not supported**, and there is no setting for it. It would hold the plain text of everything, and it would replace the phone's certificate by its own word for who is calling, which is the one thing this design
  rests on. It fails by itself: the app refuses its certificate, the Gateway refuses its connection. `Forwarded` and `X-Forwarded-*` headers are dropped.

## 6. The Gateway key

### 6.1 Format, issue, storage

- `gk_` and 32 random bytes in hex. One at a time.
- **Issue**: `POST /api/remote/key` (the window only, as 3.2). The daemon writes the key to `<config>/gateway/gateway-key.secret` (0600, atomic) and its SHA-256 to
  `<config>/gateway-key.json` (0600: `{hash, issuedAt}`). The key is in no answer: this file is the one place it exists. It is a file and not the keyring because the Gateway starts from systemd, possibly before a keyring is unlocked; `<config>/token` is kept the same way.
- Issue while one exists replaces it; the old one stops at once, with the effects of a revoke. With a `mode` other than `off` the daemon then restarts the unit, which systemd left stopped after status 22 or 24.
- **Revoke**: `DELETE /api/remote/key` (the window only): one click cuts all remote access. In order: the hash is deleted, every remote request is 401, every remote socket is closed, the control connection is closed (the Gateway ends with 24), the work every device started is stopped (section 10.2), the `.secret` file is deleted. The Paired devices stay listed and work again after a new key.
- A damaged `gateway-key.json` is moved to `.damaged` and there is no key. An issue that fails half way leaves no key at all; `<config>/gateway` must be a real folder, never a link.

### 6.2 How the daemon recognises it

In `bearer_auth` (`server/door.rs`), after the owner's token did not match: a value of the shape `gk_...` is hashed and compared in constant time.

| Case | Answer |
|---|---|
| the hash does not match, or there is none | 401 `gateway_key_refused` |
| it matches, `mode` is `off`, or the Gateway would not start with the settings (statuses 10 to 19 and 27) | 403 `remote_off` |
| it matches, no `X-KAgent-Device`, or more than one | 403 `unknown_device` |
| the device was revoked | 403 `device_revoked` |
| the device is not in the list | 403 `unknown_device` |
| otherwise | the request goes on with the **remote origin** `RemoteOrigin {device, name, remoteSession}` in its extensions |

- `X-KAgent-Device: d_<8 hex>` and `X-KAgent-Remote-Session: rs_<8 hex>` are set by the Gateway from the client certificate and its own count. The daemon trusts them **because of the key**, for everything but a Step-up. With any other credential both headers are ignored. A Remote session header that is missing, malformed or there twice counts as none (`null`): it names, it permits nothing.
- The Host check stays first and unchanged. A request with the Gateway key and an `Origin` header is 403 `forbidden` (the app is no browser).
- `from_the_window` (the routes that answer `not_the_window` today) is also true for a remote origin: a Remote session can do what the window can (its own routes of 3.2 and 6.4 excepted).
- The name `Origin::is_remote()` of `permission/origin.rs` means voice and Telegram and is **not** this. A turn from the app keeps the permission origin `Chat` (or `Voice`): the same questions are asked as in the window.
- `/api/agent/*`, `/api/capture*` and the ticket route compare their own credentials: a Gateway key is 401 there.

### 6.3 The Gateway's own door: `/api/gateway/*`

A router file of its own; it takes the Gateway key and nothing else (the owner's token is 401), without a device header.

- `GET /api/gateway/control`: a WebSocket opened with the bearer header (no socket ticket, no `Origin`). One at a time: a second one closes the first. JSON messages, 64 KB at most:

| Direction | Message | When |
|---|---|---|
| to the daemon | `{"type":"hello","version","mode","address","port","advertise","fingerprint","pid"}` | first |
| to the Gateway | `{"type":"devices","devices":[{"id","tlsKey"}],"revoked":[ids]}` | after `hello` and at every change; the whole list |
| to the Gateway | `{"type":"pairing","open":true,"until"}` or `{"type":"pairing","open":false}` | section 7 |
| to the daemon | `{"type":"pairingState","open":bool,"error"?}` | the listener opened, closed or failed |
| to the Gateway | `{"type":"drop","device"}`; answered `{"type":"dropped","device","connections"}` | revoke, section 10 |
| to the daemon | `{"type":"remoteSession","device","id","state":"opened"\|"closed","requests","at"}` | section 8.1 |
| to the daemon | `{"type":"apkDownload","device","id","versionCode","bytes"}` | a download of the APK began (section 8.5); `id` is the Remote session, `bytes` how much was asked for |
| to the daemon | `{"type":"refusedHandshakes","count","sources","since"}` | at most once a minute, only when not 0 |

  A message with another type or an unknown field ends the connection. `until` and `at` are RFC 3339 times. `sources` is a number: how many different addresses. A `pairing` message is always answered with a `pairingState`, and the
  Gateway sends `pairingState` with `open: false` by itself when the time is over.
- The daemon takes a `hello` only when its `mode`, `address`, `port` and `advertise` are those of the settings now in force; else it closes and sends no list. So a Gateway that was started before a change (from `public` to `lan`, and
  systemd did not restart it) lets nobody in. For the Gateway a connection stands from the first `devices` message on. A 401 ends it with 24 at once; every other failure, 403 `remote_off` too, is tried again.
- A ping every 5 s; 10 s in which nothing was heard is a loss. **Without the control connection the Gateway lets nobody in**: at a loss it closes every connection and both listeners at once and tries again every 2 s; after 60 s it ends with 26 and systemd starts it again.
- `POST /api/gateway/pair`: section 7.3.

### 6.4 What a Gateway key is refused

One table in the daemon (`remote/routes.txt`) gives every route and method one class: **pass**, **stepUp** (section 9.2) or **refused**. The class is looked up from the route the router **matched** (axum's `MatchedPath`), never from the text of the address.
The walk of the routes (`remote/tests_routes.rs`, over the table of `route_walk_tests.rs`) fails for a route with no class, and at run time a route with no class is refused. An address that matches no route is 404.

Refused, always **403 `machine_only`** with the message `at the machine only: <what>`:

| Routes | Why |
|---|---|
| `PUT /api/remote/settings`; `POST`, `DELETE /api/remote/key`; `POST`, `DELETE /api/remote/pairing-code`; `PUT`, `DELETE /api/remote/push/credential`; `POST /api/remote/push/test` | remote access itself |
| `PUT /api/settings` with the key `remote` | the same |
| `POST /api/ui/ticket`, `POST /api/ticket/redeem` | a window ticket is exchanged for the owner's token (the second also answers 401 by its own door) |
| `POST /api/extension/pairing-code` | pairing of the browser extension |
| `POST /api/calendar/connect`; `POST /api/mcp/servers/:name/oauth/start`, `/oauth/client`, `/oauth/wait` | a sign-in whose callback comes to this machine's loopback; it cannot end on the phone |
| `GET /api/calendar/oauth/callback`, the one-time MCP callback listener | OAuth callbacks: not under a bearer; the Gateway does not forward the first (8.2) and cannot reach the second |
| `POST /api/voice/start`, `/voice/mute`, `/voice/listen-start`, `/voice/listen-marker` | the desktop's own microphone (`POST /api/voice/stop` passes: closing it is always allowed) |
| `POST /api/ui/window`, `/ui/frame`, `/ui/ready`, `/ui/report`, `/ui/snapshot/:id`, `/ui/window-host/apply`; `GET /api/ui/window-host` | the window's own body and its answers to the daemon |

Refused by their own doors with 401, and never forwarded: `/api/agent/*`, `/api/capture`, `/api/capture/*`, `/api/gateway/*`.

Every other group of `api.md` was looked at and passes or needs a Step-up: state, sessions, messages, images, artifacts, approvals, models, tools, `POST /api/ui/tools/:name/call` (the permission engine judges the call, and what needs a
Step-up on a route raises a card that needs it, in every permission mode: 9.2), changes, alerts, tickets, desk, review, runs, compare, tasks, time and Jira, tracker, markets, training, media, memory, skills, projects, usage, health, disk, system, network, what's new. A route that opens something on the machine's screen (`/api/disk/open`,
`/api/health/open`, `/api/web/reader/open`, `/api/browser/attach/*`) passes; the app says "opens on the machine". `/api/coders/terminal` starts a coding agent there and needs the Step-up.

### 6.5 The routes of `/api/remote`

Bodies and errors in `api.md` section 34. `GET /api/remote` is for the window and the app alike; it never holds a key, a code, a credential or a push address.

**Suggested addresses.** The view the window gets also holds `candidates`: this machine's addresses that a mode would accept, so the owner need not look one up.

| Field | Meaning |
|---|---|
| `address` | the IP address, without a zone |
| `interface` | the interface that holds it |
| `kind` | `vpn`: the interface is `wg*`, `tailscale*` or `tun*`, or the address is carrier-shared; else `lan`: a private address; else `other` |
| `preferred` | for `lan`: the private address on the interface of the default route with the lowest metric (IPv4 first); without one, that of the only `lan` interface. For `vpn`: that of the only `vpn` interface. At most one of each kind, never `other` |
| `modes` | the modes whose check of section 4 takes the address (`lan`, `vpn`, `public`); made with that check, never empty |

- Only interfaces that are up. Never listed: `lo`, loopback addresses, and the bridges and virtual interfaces of containers and virtual machines (`docker*`, `br-*`, `virbr*`, `lxcbr*`, `lxdbr*`, `incusbr*`, `veth*`, `podman*`, `cni*`, `flannel*`, `cali*`, `vnet*`, `vmnet*`, `vboxnet*`).
- Read with `getifaddrs` and `/proc/net/route` (`platform.md` section 5); no program is started. A read that fails gives no suggestion.
- A suggestion changes nothing: the save and its checks are those of sections 3.2 and 4, nothing is stored or started by reading the view.
- A request of a Paired device (the Gateway key) gets the view **without** `candidates`: the phone learns nothing about the machine's networks that it did not know. An agent token is refused the route (section 3.3).

`GET /api/remote/devices` answers the `devices` of that view alone. `connected` is an open Remote session (8.1); `thisDevice` is true for the phone that asks.

`gateway.state`: `off` (the mode); `running` (the control connection stands); `refused` (the settings or the missing key refuse a start, systemd could not do it, or the Gateway ended with a status: `status` and `sentence` say which);
`starting` (systemd runs it and it is not connected yet; `status` is that of the end before, when there was one); `lost` (not connected, and nothing more is known; always so under `KAGENT_HOME`). systemd keeps the number of the last end
only: the sentence is made of it and of the settings now in force, and for 20 and 21 it names the Gateway's log.

### 6.6 The two WebSockets through the Gateway

1. The app asks `POST /api/socket-ticket` (it passes). The daemon binds the ticket to the **device** besides its socket and session.
2. The app opens `/ws?ticket=` or `/live?ticket=&session=` at the Gateway, which forwards the upgrade with the Gateway key and the device headers.
   From the daemon's 101 on the bytes go both ways as they are, pings too: the Gateway only measures the phone's frames (8.3). The socket ends at once with either side and with the control connection, and within 300 ms with the device's place in the list: that long the daemon's close frame (4003) has to pass.
3. The daemon's gate: with a Gateway key the ticket must be bound to that device; without one it must be bound to none. Else 401, and the ticket is used up. A stale `?token=` socket is never accepted with a Gateway key: 401.

**`/live` of a phone.** Everything the voice session starts has the device behind it, tasks of its own too (`live/phone.rs`; a test reads the sources for a task that begins without it), so the broker refuses a spoken yes where a Step-up is needed (9.4) and a revoke finds the work.
The session does not hold the desktop's window open, pauses no media there, is never the session that was started at login, and is not stopped by the desktop's lock. When the device goes out its socket closes with 4003 at once; the session has a second to end by itself and is dropped then, and its tool calls end with it.

- **No audio of the desktop.** The microphone and the speaker of the call are the phone's, for live and for pipeline voice, also with `voice.audio = daemon`: `/live` has no way to the daemon's recorder, player or echo module (`voice-audio.md` section 4, rules 1 and 9), and `GET /api/voice/state` says `running: false` during the call.
- **What passes and what does not**: `/live` with a ticket of the device, `POST /api/voice/stop`, and reading the state, the levels and the devices pass. `POST /api/voice/start`, `/voice/mute`, `/voice/listen-start` and `/voice/listen-marker` are `machine_only` (6.4). `/voice/stop` ends the desktop's session, never the phone's own call: that ends with `stop` on its socket.
- **One voice session at a time.** A phone's call is refused with `{"type":"status","status":"error","detail":"busy"}` while any other voice session is open: a page's at the desktop, the daemon's own audio, another phone's, in whatever conversation. It is decided under the lock that enters the session in the list, so of two phones that call at once one gets in. A refused call leaves no trace in the list and, but for the loser of such a race, makes no conversation.
- **A call ends when its client is gone, at any moment**: `stop`, a close and a lost socket end the session and give its place back at once, also while the live engine connects to its server or waits to try again. So a phone that hung up keeps nobody waiting: the next call and the daemon's own audio are not "busy" for it. This holds for a page's session too (`api.md` section 5).
- **The other way round** a page at the desktop is not refused because a phone calls: both run, each in its own conversation (the conversation of the call itself is "busy" for the page, as for any second socket). The call goes on. A start of the daemon's own audio (`POST /api/voice/start`, the tray, listen on start) is `busy` while a phone calls, as it is beside a page.

The daemon keeps for every open remote socket which device it belongs to, so it can close it itself (section 10).

## 7. Pairing

### 7.1 The pairing code and the QR code

- `POST /api/remote/pairing-code` (the window only): the code is 20 random bytes as **32 characters** of the base32 alphabet `A-Z2-7`. Valid **120 s**, **one use**, in the daemon's memory only. A new request replaces it. The page shows it as a QR code only, never as text.
- The answer: `{payload, qr, expiresAt, ttlSec: 120}`, `Cache-Control: no-store`. This answer is the one that holds the code: `payload` is the text of the QR code and `qr` is that text already encoded, so the page needs no encoder.
  `qr` is `{size, rows}`: `rows` holds `size` strings of `size` characters, `1` a dark module and `0` a light one, without the quiet zone. The daemon makes it with the crate `qrcode` (0.14, no image or SVG feature):
  byte mode, error correction M, the smallest version that holds the text. The page draws it as SVG, dark on white in every skin, with a quiet zone of four modules.
- The code ends when it is used, after 120 s, when the owner ends it, at a new code, at the 5th wrong code, and with the control connection or the pairing listener.
- The payload, UTF-8 JSON on one line, at most 512 bytes (`n` is cut until it fits), QR byte mode, error correction M:

```json
{"k":"kagent-pair","v":1,"h":"192.0.2.10","p":7443,"ph":"192.0.2.10","pp":7444,"f":"<43 characters>","c":"<32 characters>","m":"m_0123456789abcdef","n":"tower","t":1798761600}
```

| Field | What |
|---|---|
| `k`, `v` | what this is, and its version; the app refuses any other |
| `h`, `p` | the address and port for Remote sessions (`advertise`, `port`) |
| `ph`, `pp` | the pairing listener |
| `f` | the Gateway's certificate fingerprint (5.4), as the Gateway said it in `hello` |
| `c` | the pairing code |
| `m`, `n` | the machine's id (random, made once, kept in `remote-devices.json`) and its host name for display (at most 40 characters) |
| `t` | when the code ends, unix seconds |

It is no link and has no scheme: no app and no web page can start a pairing by opening an address.

### 7.2 Before a code is made

409 `conflict` with the sentence: `turn remote access on first`; `the Gateway is not running: <its last sentence>`; `set a pairing address: a phone is paired in your home network only` (no pairing address); `10 phones are paired: revoke one first`.
After the checks the daemon sends `pairing open` and waits up to 3 s for `pairingState`; a failure is 409 `the pairing listener cannot open: <reason>` and no code comes into force. The code is in force only from that word on.

### 7.3 The exchange

The pairing listener is open **only while a code is valid**. TLS as in section 5 but **without a client certificate**. It takes one request, `POST /pair` (`application/json`, 8 KB at most), and closes the connection after the answer. At most 4 connections, 10 s each; more, and every other path or method, is closed without an answer. The source rule 4 of section 4.1 applies in every mode, `public` too: private sources only.

1. The app scans the QR code, checks `k`, `v`, `t`, and connects to `ph:pp`, accepting only the fingerprint `f`.
2. The app makes two **new** P-256 keys for every pairing (the keys of a revoked phone are refused, 7.5) in the hardware keystore, with StrongBox where the phone has it: the **device key** (TLS) and the **Step-up key** (use needs the owner every time, section 9.5). Private keys never leave the keystore. A key that is not in a trusted environment or StrongBox (`KeyInfo.securityLevel`) ends the pairing on the phone.
3. The app builds the pairing statement, UTF-8, lines ended by `\n`, keys as base64url of the 91-byte SubjectPublicKeyInfo:

```
KAgent pairing v1
machine: <m>
fingerprint: <f>
name: <the phone's name, 1 to 40 characters, no control characters>
deviceKey: <...>
stepUpKey: <...>
```

4. It sends `{"v":1,"name","deviceKey","stepUpKey","proof","deviceSig","stepUpSig"}`: `proof` is HMAC-SHA256 of the statement with the code's 32 ASCII characters as the key; the two signatures are ECDSA P-256 with SHA-256 over the statement by each key, in ASN.1 DER (`SHA256withECDSA` of Android) (the second shows the first fingerprint prompt, so a phone where Step-up cannot work is not paired). `proof` and the signatures are base64url without padding too, as the keys (122 characters each; the proof 43). This is the certificate request: no PKCS#10, no other form is accepted, an unknown field is a bad shape. **The code itself is never sent.**
5. The Gateway checks sizes and shapes only and forwards the same bytes to `POST /api/gateway/pair`, with the phone's address in `X-KAgent-Source` (for the audit log only). Of the daemon's refusals it passes on those of 7.4; anything else is 503 `daemon_unreachable`.
6. The daemon checks, in this order: a code is in force; the shapes (a P-256 point on the curve, a clean name); the proof, in constant time, over a statement it builds itself with its **own** `m` and `f`; both signatures; fewer than 10 devices; neither key known. Then the code is used up, and the device is written to `<config>/remote-devices.json`:
   `{id: "d_<8 hex>", name, tlsKey, stepUpKey, pairedAt, lastSeen: null, failures: 0}`. It sends the new `devices` list and answers `{deviceId, name, machine}`.
7. The Gateway waits until the list it holds has this id with exactly `deviceKey` (5 s at most, else 503), signs the client certificate for that key (subject `CN=<device id>`, client authentication only, 10 years) and answers `{deviceId, certificate (PEM), machine, advertise, port}`. The listener closes.
8. The app connects to `h:p` with it and shows "Connected to <n>".

**Why the proof**: a compromised Gateway cannot put its own Step-up key in the place of the phone's, because it never sees the code and cannot make the HMAC; 160 random bits cannot be guessed from the proof. So the key the daemon checks Step-up with is the phone's.

A device that is not seen within 10 minutes after pairing (the answer was lost) is removed from the list (`revoked` with the cause `unseen` in the audit log; it is not among the revoked ids, because it never had a use). At every pairing the daemon raises a desktop notification and a notice: "A phone was paired: <name>. Not you? Revoke it in Settings -> Remote access."

### 7.4 Refusals and the lock

| Case | Status, code | Counts as a wrong code |
|---|---|---|
| no code in force, used or expired | 403 `no_code` | no |
| a bad shape, the two keys the same, a point that is not on the curve | 400 `invalid_input` | no |
| the proof is wrong; also a proof with the code before, while a new one is in force | 403 `wrong_code` | yes |
| the 5th wrong code | 403 `locked` | the code is discarded and the listener closes |
| a signature is wrong | 403 `wrong_key` | yes |
| a key that is known already (as either key of a device), a key of a revoked device, 10 devices | 409 `conflict` | no; the code stays in force |

**The lock**: after 5 wrong codes pairing stays shut until the owner makes a new code at the machine; no time opens it. The page says "Pairing was stopped after 5 wrong codes. Make a new code." Paired devices are not touched by any of this.

### 7.5 `remote-devices.json`

`{schemaVersion: 1, machine, devices: [...], revoked: [{id, name, at, cause}], revokedKeys: [...]}` (0600, atomic; the last 50 revoked). `revokedKeys` holds both public keys of every device that was ever revoked, without a limit: none of them is paired again. `push` of a device is in `remote-app.md` section 4.2. `lastSeen` is written at most once a minute. A file that cannot be read is moved to `.damaged` and **nobody is paired**.

### 7.6 Who cannot start it

A Remote session and the Gateway key (403 `machine_only`), an agent token (403), any tool (section 3.3), a program without KAgent's `Origin` (403 `not_the_window`; known limit in 15.2). `DELETE /api/remote/pairing-code` ends a code early; closing the page does so too.

**The code ends when the window goes out of sight.** A window that is hidden is not unloaded, so its page says nothing: the daemon ends the code itself (cause `ended`) when KAgent's window goes from shown to hidden (its close button, the shortcut, the tray, Alt+F4 in the window of its own) or its host ends while it was shown. A code that is being made at that moment is not given. Known limit: the daemon does not learn that the owner minimised the window with the window manager, or closed a plain browser tab in a way that sends nothing; there the 120 s end it.

## 8. The Remote session

### 8.1 What it is

The Gateway opens one (`rs_<8 hex>`) at the first accepted connection of a device that has none, and closes it 60 s after that device's last connection closed. All connections of a device share it. There is no log in, no cookie, no lifetime to renew. The app drops its connections within 5 s when the phone locks, and the device key cannot be used while the phone is locked, so none starts then.

### 8.2 Pass-through

HTTP/1.1 and WebSocket only. `api.md` is the contract: status, headers and body of the daemon's answer reach the phone unchanged and streamed (never collected in memory), except as below.

- **Paths**: `/api/...`, `/ws` and `/live` are forwarded, byte for byte as they came. The Gateway answers `/gateway/health` (`{"ok": true}` and nothing else), `/gateway/version` and `/gateway/apk` (section 8.5) itself. Everything else is 404 `not_found`, `/` too: the web UI is never served. 404 also for `/api/agent`, `/api/capture`, `/api/gateway`, `/api/ticket`, `/api/calendar/oauth` and anything under them. 400 `invalid_input`, and the connection closes, for a target that is not origin form, a decoded `.` or `..` part, `//`, a backslash (raw or encoded), a percent sign without two hex digits, a control character (raw anywhere, encoded in the path: a query may hold `%0A`), a `#`, or any other byte that is not printable ASCII. The path is decoded once, as the daemon does it, and an encoded slash counts as a slash in these checks and in the 404 list (`/api/agent%2Fstatus`); elsewhere it stays part of an id. These lists are a second wall: the daemon's class (6.4) decides.
- **The head is judged as raw bytes**, before the HTTP library reads it, because the library is kinder than this page: HTTP/1.1 only, lines end with `\r\n` and nothing else, no continued line, one body length. Anything else is 400 and the connection closes. A request that was sent before the one before it was answered (pipelining) is 400 too.
- **Request headers forwarded**: `Accept`, `Accept-Language`, `Content-Type`, `Content-Length`, `Transfer-Encoding`, `Range`, `If-Range`, `If-None-Match`, `If-Modified-Since`, `X-KAgent-Step-Up`, and for the two sockets `Sec-WebSocket-Key`, `-Version` and `-Protocol`, with `Connection: Upgrade` and `Upgrade: websocket` of the Gateway's own. `Sec-WebSocket-Extensions` is not forwarded: the size of a packed frame says nothing of its message. Everything else is dropped, `Expect`, the trailers of a body and `X-Forwarded-*` too. Of the answer only the headers of the connection itself are changed (`Connection`, `Keep-Alive`, `Transfer-Encoding`, `TE`, `Trailer`, `Upgrade`).
- **Set by the Gateway**: `Host: 127.0.0.1:<port>`, `Authorization: Bearer <Gateway key>`, `X-KAgent-Device`, `X-KAgent-Remote-Session`. What the phone sent under these names is dropped first: a device cannot name another device.
- **Refused**: a request with an `Origin` header (403 `forbidden`), with both `Content-Length` and `Transfer-Encoding` or a repeated `Content-Length`, equal or not, or a `Transfer-Encoding` other than `chunked` (400 and the connection closes).
- A daemon that does not answer: 503 `daemon_unreachable`. A 401 `gateway_key_refused` from the daemon becomes 503 `gateway_key_refused`; every other 401 passes. One connection to the daemon for each request, closed with it: a phone that goes away ends its request. No answer within 15 minutes: 504 `timeout`.
- **Never forwarded and never logged**: the Gateway key, a client certificate, a socket ticket, a query string, a body. The Gateway logs a line per Remote session, not per request. It starts no program, so nothing from the phone can reach a command line.

### 8.3 Limits at the Gateway

| Limit | Value | Past it |
|---|---|---|
| handshakes in progress, all sources | 64; 10 s each. Of them at most 8 for one source that no Paired device came from in the last 24 h, and 48 for all such sources together: 16 places are left for the phones' own addresses | the connection is closed |
| connections per device | 16 | the one that rests longest is closed; when all carry a request or a socket, the new one |
| request line and headers | 8 KB and 16 KB, 100 headers; 10 s to arrive, from the first byte | 431 `too_large`, 408 `timeout`; the connection closes |
| body | 2 MiB; on `POST` 9 MiB for `/api/sessions/:id/images`, 21 MiB for `/api/ocr/read`, 41 MiB for `/api/sessions/:id/artifacts` (each as the daemon's own) | 413 `too_large`: by its `Content-Length` before the daemon is asked, else where it passes the limit, and the daemon never gets the end |
| a body of which nothing arrives, an answer of which the phone takes nothing | 120 s | 408 `timeout`; closed |
| requests per device, all its connections together | 20 a second, 100 at once in a burst, those the Gateway answers itself too; 32 running | 429 `rate_limited` with `Retry-After: 1` |
| sockets per device | 4 on `/ws`, 1 on `/live`, apart from the 32 | 429 `rate_limited` with `Retry-After: 1` |
| a message on a socket, from the phone | 1 MiB, its fragments together | the socket is closed (1009); no byte of the content past the limit reaches the daemon |
| an idle connection | 120 s (a socket: the daemon's ping) | closed |
| downloads of the APK per device | 10 within an hour, counted for as long as the Gateway runs, whatever its Remote sessions | 429 `rate_limited` with `Retry-After` |

### 8.4 Failures and growing waits

**Per source address, in the Gateway** (memory only; IPv6 by /64; at most 4096 sources, the quietest dropped first). A failure is a handshake refused by 5.4, one that did not end in its 10 s, or a connection that is no TLS. A source the mode does not take is closed each time and only counted for the audit log, as is a connection closed because of a wait or a full house: neither makes a wait longer.

- 5 failures within a minute: new connections from that source are closed before TLS for 10 s; each further failure after that doubles it, up to 1 hour. An hour without a failure clears the count.
- **A source from which a Paired device was let in during the last 24 hours is never shut out**: it is held to 10 handshakes a second instead. Behind a relay or a router every phone and every stranger has the same address, and a stranger must not be able to lock the owner out.
- Open connections are never touched by this count.
- When the 4096 places are full, a source a Paired device came from is dropped after all others.

**Per Paired device, in the daemon** (`failures` and `failedAt`, stored). A failure is: a Step-up answered `step_up_unknown`, `step_up_mismatch` or `step_up_bad_signature` (9.4), or a request answered `machine_only` for a row the table of 6.4 names (`PUT /api/settings` with `remote` is one). A wrong method on a known route, an unknown route and a route nobody decided about are refused as before and do not count: they come from an app of another version more often than from a thief. An expired challenge, a missing one, a fingerprint the phone refused and an ordinary 4xx do not count.

- "In a row" ends with a Step-up that was accepted, or after 24 hours without a failure. Ordinary requests do not end it (else a thief could reset it at will).
- From the 3rd on, `POST /api/remote/step-up/challenge` and requests that carry a Step-up answer 429 `slow_down` with `Retry-After` (they count for nothing, and a challenge that was asked before stays): 2 s, doubled each time, at most 5 minutes.
- **The 10th in a row unpairs the device**: a revoke with cause `failures` (section 10), and a notice in the window. Other devices keep working.

### 8.5 The app's APK

The Gateway offers a Paired device the APK of the release it runs from, and nothing else: no address, name or version of the request chooses a file. Both routes are answered behind the mutual TLS of 5.4, so a
stranger and a revoked device fail in the handshake and never reach them. The pairing listener (7.3) does not have them: the first install is by hand (`remote-app.md` section 6).

- **The place**: `<release>/apk/kagent.apk` and `<release>/apk/kagent.json`, put there by `scripts/install.sh --with-apk` (section 14). `<release>` is the installed release the program runs from (`<release>/bin/kagent-gateway`
  with the marker file, no folder writable by others). A Gateway run from a build folder offers nothing. There is no setting for it. The agent cannot write there unasked: the install folder is protected (`hooks/protect.rs`).
- **The description** (`kagent.json`, the sidecar) is made by the owner's build step (`scripts/describe-apk.py`, section 14.1). JSON, at most 4 KiB, all fields needed, an unknown one refuses the file:

| Field | Rule |
|---|---|
| `versionCode` | 1 to 2100000000 |
| `versionName` | 1 to 64 printable ASCII characters, no space |
| `commit` | the 40 hex digits (lower case) of the commit the APK was built from |
| `bytes` | the size of the APK, 1 to 209715200 (200 MiB) |
| `sha256` | of the APK, 64 hex digits, lower case |
| `signerSha256` | of the signing certificate (DER), 64 hex digits, lower case, as `apksigner verify --print-certs` prints it |

- **Checked once, at the start of the Gateway**, on the open file: both are regular files, no links, of the user the Gateway runs as and not writable by group or others; `commit` is the commit the Gateway was built from, and its tree was clean; the size is
  measured and the SHA-256 computed here, and both must be the sidecar's. One miss and nothing is offered, with one line in the log that says why. The Gateway starts all the same. An APK that is not there is no fault.
- **Changed later**: the file stays open, so a file put in its place is not served. At each request and after each piece read, the size and the times of change of the open file must still be those of the check; else nothing is offered
  any more, and an answer on its way is cut off (it is shorter than its `Content-Length`). A new APK is offered after the next start, which an install does.
- **Data, never a program**: the Gateway reads bytes. It does not unpack the APK, run it, or read a signature, and it holds no signing key. `signerSha256` is what the sidecar says, **not verified here**: the app compares the certificate of the
  file itself with its own (`remote-app.md` section 6), and that check is what a compromised Gateway cannot pass.

`GET /gateway/version`: 200 `{commit, daemonVersion, minApp, apk}`. `commit` is the Gateway's (12 hex digits or `unknown`), `daemonVersion` the version of the release (both programs have one), `minApp` the lowest `versionCode` this release works with (a
constant, 1 now). `apk` is `{versionCode, versionName, bytes, sha256, signerSha256}`, or `null`: no update is offered.

`GET /gateway/apk`: the file.

| Answer | When |
|---|---|
| 200 | the whole file: `Content-Type: application/vnd.android.package-archive`, `Content-Length`, `Accept-Ranges: bytes`, `ETag: "<sha256>"` |
| 206 | one range of bytes (`Range: bytes=a-b`, `a-` or `-n`) with `Content-Range`: a download that broke off goes on. With an `If-Range` that is not the `ETag`, with several ranges or with one that cannot be read: the whole file, 200 |
| 404 `not_found` | "no app update is offered" |
| 416 `range_not_satisfiable` | the range begins past the end; `Content-Range: bytes */<bytes>` |
| 429 `rate_limited` | the eleventh download of this device within an hour, `Retry-After` in seconds; a range counts as one. The limits of 8.3 count too |

The file is read a piece at a time and never held in memory. Another method is 404, as on every route of the Gateway's own. Each download that begins is one line in the audit log (`apkDownload`, section 13).
The routes are the Gateway's: the daemon has none for them, so they have no class in `remote/routes.txt`.

Not built yet: the 426 `app_too_old` of `remote-app.md` section 6. The Gateway says `minApp` and refuses no app by it.

## 9. Step-up

### 9.1 What it is for

In every mode, `lan` too. It never makes a card where the window has none, and it never replaces a card: it is asked **on top** when a remote origin says yes to one of these. The window's own approvals, voice at the desktop and Telegram do not change at all.

### 9.2 What needs it

**The rule: what needs a Step-up on a route needs it also when a tool call does the same thing, in every permission mode, by chat, by the direct tool route and by voice.** The call says so itself (`CallAssessment.widens`, set by the tool's
`assess`), and with a phone behind the call (`audit::remote::current()`) the engine asks for it in every mode, `trusted` and `full` too, before every override, remembered rule and entry of the allow list. The card carries the flag, so its yes from a
phone is signed. Nothing of it is remembered for a phone. Without a phone behind the call the flag decides nothing: the window, voice at the desktop and Telegram ask as they always did.

**Words of a phone in work of others count too.** A phone can write into a turn it did not start: a message into the running turn, the text of its answer to a question or of its no, a new todo list, a message to a running subagent (a plain one or an
interruption), a message, an answer or a correction of the plan to a workflow run. From that moment to the end of the turn the device stands behind every call of it, as in a turn it started: a call of the table below asks in `full` and `trusted` too, no
allowance of the conversation covers it, and the phone's yes is signed. Which call came from which words is not guessed. At the window the owner answers the card with a click as before. A subagent keeps it for as long as it is known, a run for all its
workers, also those that start later (`words` in its record); the turn that reads the report of such a subagent or run has it from there on. The next turn of the window has it no more. What such a turn starts (a subagent, a background command, a run) is
started by the device (10.2). In code: `agent/behind.rs`, `workflow/behind.rs`. Not covered, because it is content at rest and no word into running work: what the device wrote into a memory, a ticket or a note that a later turn of the window reads, and
the history of a conversation.

**A. An approval** (`POST /api/approvals/:requestId`), when the decision is `allowOnce`, `allowSession` or `allowAlways` and the waiting card (`permission/broker.rs` `ApprovalRequest`) has one of:

| On the card | Defined in |
|---|---|
| `privileged` or `rootAction` | `priv-ops.md` sections 3 and 8; for the network guard's changes `network-guard.md` section 13.4 |
| `destructive` | `safety::destructive_reason` (`tools.md` section 16, `allow-list.md` section 4 class F), KAgent's own files and credentials (`token-guard.md` section 2, `hooks.md` section 5). In `full` a destructive call inside the project of the conversation runs without a card (`full-control.md` section 2.1): not with a phone behind it |
| `widens` | the tool calls that do what class B does: `skill_save`; `sessions` `move`, and its `export` into a folder of KAgent's own; `tasks` with every action but `list`, `history` and `cancel`; `settings` `set` on a key of the first row of B; `coder_run` with a profile that skips the checks of its tool, or one that is not known; `home` on a sensitive device (`home-assistant.md` section 7: a lock, an alarm, a door), and every other call only the owner allows (`CallAssessment.owner_only`); `router_block_ip`, `router_unblock_ip`, `network_quarantine`, `network_release`, `guard_pause`; a file tool, a shell command or typed text that writes into KAgent's folders of skills; `undo_change` (also behind `POST /changes/:id/undo`) of a change whose undo runs as root, takes a block, a quarantine or a lockdown of the network guard away, or writes a skill or a file of KAgent's own configuration. A proposal of an outside agent (`agent-integration.md`) carries it when one of its calls does |
| `clickOnly` | the card of a project's provider rule (`routes.md` section 12.12.2): a model or a conversation would get content of a project whose rule does not let it. The rule keeps that decision for the owner's click, so a phone's is signed |
| any card, with the decision `allowAlways` | it writes a rule or an entry of the allow list: `rules` is a protected key, `allow-list.json` a protected file |

**Every tool is decided.** `remote/tools_pinned.txt` lists each tool that changes something, and each action of it, as signed or as plain with the reason; a tool in neither fails the test (`tests_every_tool.rs`), as a route without a class does (6.4). The tools of an MCP server are plain: what they do is not known here, they ask as the owner set it, and which servers there are is signed.

`deny` never needs one. A plan, a question (`answer`) and a spend card do not. An `answer` on a card of the table does: the loop takes an answer to a tool call as an allow. No challenge is made for it, because its words would not be signed: from a phone such a card is allowed with the three decisions above or not at all.
The broker checks this itself (`PermissionBroker::resolve`), so no other handler goes around it.
What only the owner's own window may do (ending a lockdown with Undo, `network-guard.md` section 22.5) a phone may do when its card was signed: the tool then runs as answered by a Step-up (`audit::remote::unsigned()` is false), and only that call.

**B. A request that changes a protected setting or its like, without a card.** The rule: what changes the agent's instructions, what it may do or what it may reach, what sends code, text or money out, and what starts a program or opens a door needs a Step-up; what only takes one of these away does not. Today the window saves these directly, so the approval is the owner's own click; from the phone that click is signed. The table `remote/routes.txt` has them as class `stepUp` (every method but `GET` unless said):

| Group | Routes under `/api` |
|---|---|
| protected keys | `PUT /settings` when a leaf of the body is protected, or stands above a protected key (`settings_tool/keys.rs` `is_protected`), whatever its value; the same for `memory.embeddingModel` (which provider gets the text of the memories), `desktop.projectRoots` (which folders count as projects) and `skills.disabled` (it switches skills on), and for `vision.images` with any value but `textOnly` (`ocr.md` section 10.6: pictures go to a model); `PUT /health/weekly` |
| what the agent may do | `/allow-list`, `/allow-list/:id`; `/hooks`, `/hooks/:id`, `/hooks/:id/test`; `/agents/:name`; `/coders/:name`; `/agent-tokens`, `/agent-tokens/:id`, `/agent-tokens/:id/unlock`; `/workflows`, `/workflows/:name`, `/workflows/:name/duplicate`, `/workflows/:name/schedule`; `/flows`, `/flows/:name`, `/flows/:name/run`, `/flows/:name/schedule`, `/runs/:id/nodes/:node/answer`; `/tasks`, `/tasks/:id`, `/tasks/templates/:id`, `/triggers`, `/triggers/:id`, `/triggers/:id/receipts/:hash/start`, `/triggers/:id/mismatch/dismiss`, `/mail-watches`, `/mail-watches/:id`, `/mail-watches/:id/enabled` unless the body is exactly `{"enabled": false}` (`mail-watch.md` section 2 rule 11), `/mail-watches/:id/password`, `/mail-watches/:id/check`, `/mail-watches/:id/receipts/:hash/read`, `/mail-watches/:id/mismatch/dismiss` (what runs unattended); `/skills/sources`, `/skills/sources/:id/sync`, `/skills/import`, `/import/commands` (instructions for the agent that others wrote); `POST /skills`, `PUT /skills/:name`, `PUT /skills/:name/enabled` unless the body says `enabled: false`, `DELETE /skills/:name/project` (a skill of one project becomes one of all), `POST /media/recipes`, `PUT /media/recipes/:name` (a recipe is a skill): a new skill is on at once; `PATCH /projects/:name` with `coderProfile` (a profile can be one that skips the checks of its tool) |
| the folder of work | `POST /projects`; `PUT /sessions/:id/project`, and `POST /sessions`, `POST /runs`, `POST /compare` with a `project`, when the folder is not one of the owner's projects (what he added, what is under his project roots, and what is in one of these), and when a conversation leaves a project that has a provider rule (`routes.md` section 12): a folder brings its instructions, its rule and what full control may touch without a card. The handler asks (`class.rs` `BY_HANDLER`, `project_api/phone.rs`), with the path it stores |
| unattended work of the desk (`factory.md` section 12) | `/tickets/:key/desk/start`, `/desk/resume`: plans start by themselves after it, and Resume ends the pause of the kill switch. `/tickets/:key/move` (12.11) has the class too and its handler refuses a phone even with the Step-up: only the window moves a ticket out of the Inbox. So a move to `todo` from a phone leaves no record in the queue and starts nothing, and `textIsMine` from a phone is refused. No tool does what these two do: a ticket the agent moves is never the owner's move (`Mover::Other`), and `tickets` `plan_todo` starts what the Plan button starts, once |
| programs and where text goes | `/mcp/servers`, `/mcp/servers/:name`, `/mcp/servers/:name/restart` (it starts the server's program), `/mcp/servers/:name/tools`, `/mcp/servers/:name/tools/:tool`, `/mcp/servers/:name/oauth/logout`, `/mcp/paste`, `/mcp/test`, `/import/mcp`; `POST /providers`, `/providers/:id`; `/providers/:id/credentials`, `/providers/:id/credentials/:name` |
| security checks (`security-checks.md` section 22; opened to a phone on 2026-12-31, refused before) | under `/seccheck`: every change and every start (`/settings/confirm`, `/selftest`, `/targets`, `/targets/:id`, `/verify`, `/run`, `/audit`, `/cloud-code`, `/decoys`, `/findings/:id/state`, `/retest`, `/ticket`), and the reads that hold a secret: `GET /targets/:id/secrets`, `GET /findings/:id/words`, `GET /findings/:id/evidence/:sha`, both `GET .../export`. `PUT /settings` with `seccheck` is a protected key. The other reads and `POST /runs/:id/stop` pass |
| what leaves the machine in the owner's name | `/runs/:id/pushes/:task`, `/runs/:id/pulls/:task` (code to a git host); `/runs/:id/export` (a file with a run's prompts, `workflows.md` section 33); `/tickets/:key/jira/create`, `/tickets/:key/jira/update`, `/time/day/:date/log` (Jira) |
| memory | `PUT /memory/:name` of the core files `user` and `machine` (they are in every prompt), and of a memory that waits for the owner's review (`memory.md` section 11.1: his yes makes text that others wrote his own). The handler asks, and once more under the lock of the store. Every other memory is content, and no Step-up |
| alerts | `POST /alerts/:id/ack` of an alert that always asks (`alerts.md` section 1.1, rule 2: severity `high`, or a rule that can be an intruder's trace), as the tool `ack_alerts`: the alerts are how the owner learns of an intruder. The handler asks (`class.rs` `BY_HANDLER`, `watch/ack/route.rs`), by the alert as it is and as the request says it was shown. Every other alert needs no Step-up |
| commands to run | `POST /runs/:id/plan` unless the body says `action: "reject"` (a yes starts the workers); `/training/hub/datasets/:key/prepare` (it starts the reader of the files); `/runs/:id/checks/approve`, `/compare/:id/checks/approve`, `/backtests/:id/checks/approve`, `/evalsets`, `/evalsets/:name/revisions`, `DELETE /evalsets/:name`, `POST /backtests`, `/backtests/:id/stop`, `/backtests/:id/continue`, `/checks/approvals/:id`, `/checks/sandbox`; `POST /training/runs`, `/training/runs/:id/resume` (it takes a new budget), `/training/runs/:id/use`, `POST /training/env/setup`; `/coders/test`, `/coders/terminal` (each starts a coding agent's program) |
| secrets and other doors | `/telegram`, `/telegram/token`, `/telegram/pairing-code`, `/telegram/pairing`; `/calendar/client`, `/calendar/disconnect`, `/calendar/maps-key`; `/web/brave-key`; `/voice/providers/:id/key`; `/markets/stocks-key`; `/local-models/hub/token`; `/home-assistant/token`; `/time/jira/credential` |
| the network and the watchers | `/net/router`, `/net/unblock`; `/netguard/blocks`, `/netguard/blocks/:id`, `/netguard/quarantine`, `/netguard/lockdown`, `/netguard/pause`, `/netguard/lists/:kind`, `/netguard/dns/session`, `/netguard/capture`; `/sentinel/honeytokens`, `/sentinel/rebaseline` |
| files and programs on the machine | `/disk/cleanup/:group/remove`; `DELETE /local-models/:id`, `/local-models/catalog`, `/local-models/library/file`; `/local-models/folder`, `/local-models/folder/repin`, `/local-models/folder/move`; `/local-models/migrate`, `/local-models/migrate/:id/continue`, `/undo`, `/backup`; `/local-models/runtime`, `/local-models/runtime/setup`, `/local-models/runtime/rollback`; `/ocr/install`, `DELETE /ocr/:what`; `/voice/local/:engine/install`, `DELETE /voice/local/:engine/:choice`; `DELETE /training/hub/datasets/:key`, `DELETE /training/runs/:id`; `/footprint/unit` |

Not in it, though a protected file is behind them, because they are the owner's content and give nobody a permission: conversations, memory (but for the row above), projects (their name and note, and removing one), a skill that is switched off or deleted, the order of providers, stopping or running once what exists already.
Not in it either: what only narrows or ends something (`/desk/pause`, `DELETE /extension/keys/:id`, `DELETE /training/env/setup`, `/mcp/servers/:name/oauth/cancel`, `DELETE /web/reader/profile`), what runs nothing (`/allow-list/check`, `/media/recipes/:name/render`), one read through the guard of outgoing requests (`/markets/feeds/test`), KAgent's own cleanup within its caps (`/footprint/sweep`), unloading models (`/resources/free`), a card shown again whose yes is signed (`/runs/:id/pushes/:task/reopen`), plan mode (`/sessions/:id/plan`), a name (`/netguard/devices/:mac/name`),
instruction files that wait for the owner's review (`/import/instructions`), and models, which are data: their download, their place in the library and in Ollama (`/local-models/downloads`, `/pull`, `/library/add`, `/library/ollama`). A new route gets its class when it is written (6.4).

### 9.3 The challenge

1. The app sends the request as the window would. The daemon answers 403 `step_up_required` and does nothing. The app needs no table of its own.
2. `POST /api/remote/step-up/challenge` with one of
   `{"kind":"approval","requestId","decision"}` or `{"kind":"request","method","target","bodySha256"}` (`target`: the path with its query as it will be sent; `bodySha256`: lower case hex of the exact body bytes, of the empty string when there is none).
   `decision` is `allowOnce`, `allowSession` or `allowAlways`. A field that is not named here is refused. Errors: 400 `invalid_input` for another shape, and for a request or an answer that needs no Step-up or can have none; 404 `not_found` when no such card waits; 429 `slow_down` (8.4); 403 `forbidden` for anybody but a Paired device.
   Whether a `target` may need one is only read from its text here; what the request is, is judged when it comes. The answer is `Cache-Control: no-store`.
3. The answer: `{challengeId: "su_<16 hex>", content, statement, expiresAt}`. For an approval `content` is the waiting card as canonical JSON (sorted keys, no spaces, as in the audit log); for a request it is `""`.
4. The daemon keeps the challenge in memory: the device, the subject, the decision, the digest, the nonce, the expiry. At most 8 per device (a 9th drops the oldest). Valid **60 s**, by the clock of the day and by one that nobody sets, whichever is over first; **one use**.
   It is bound to the **Remote session** that asked, too. That is not in the statement, because the app does not know the id of its session: after a new connection to the Gateway a new challenge is asked. A revoke forgets those of the device; mode `off`, new settings of the Gateway and the end of the key forget all.

**What is signed** is the statement, exactly these UTF-8 lines, each ended by `\n`:

```
KAgent Step-up v1
machine: m_0123456789abcdef
device: d_1a2b3c4d
kind: approval
subject: <requestId>            (a request: <METHOD> <target>)
decision: allowOnce             (a request: -)
digest: <64 hex>
nonce: <64 hex>
expires: <unix seconds>
```

`digest` is the SHA-256 of the `content` bytes for an approval, and `bodySha256` for a request.

**The app does not trust the statement it is given.** For an approval it draws the confirmation sheet **from `content`**, hashes those same bytes, and builds the statement itself from its own machine id, device id, request id and decision, taking only the nonce and the expiry from the answer; if the two texts differ it stops with "This request changed on the way. Nothing was approved." So what the owner reads is what he signs, also when the Gateway lies: a changed card has another digest, and the daemon refuses it.

### 9.4 The answer and its check, in the daemon

The app sends the **original request again, unchanged**, with the header `X-KAgent-Step-Up: <challengeId>.<signature>`: ECDSA P-256 with SHA-256 over the statement, DER, base64url without padding.

Checked in this order. The challenge is taken out at step 2, so every try uses it up, a wrong one too. All refusals are 403 but the last, and **nothing of the request has run**.

| Step | Refused when | Code |
|---|---|---|
| 1 | the device is not paired now | `device_revoked` |
| 2 | the header is malformed or there twice, or the id is unknown, used, or made for another device or another Remote session (it is used up then too) | `step_up_unknown` |
| 3 | it is older than 60 s | `step_up_expired` |
| 4 | the kind, the request id or method and target, or the decision is not the challenge's | `step_up_mismatch` |
| 5 | the digest is not that of the card **as it waits now**, or of the body that arrived | `step_up_mismatch` |
| 6 | the signature is not valid for the `stepUpKey` recorded at pairing | `step_up_bad_signature` |
| 7 | the card was answered meanwhile | 404 `not_found`, as today |

The lengths and characters of the header are judged before anything else is done with it. The body is read once, at most the 2 MiB of the API (413 `invalid_input` above that, and no failure).

- **Enforced in the broker, not in the route**: `PermissionBroker::resolve_proven` takes a `StepUpProof`, a type only the check above can make, and compares it once more with the card, the decision and the device under the lock it answers under; every way to answer a card returns false for a card of 9.2 A without one when a device is behind the caller, and for a yes of a device that is out. A new route or a bug in a handler cannot allow such a card.
- **Cards of the machine alone** (`security-checks.md` section 10, today the card of `security_check`): the broker refuses a yes from a paired device, with a Step-up too, and from Telegram; `POST /approvals/{id}` answers 403 `machine_only`. A no is taken.
- For class B the check is a middleware behind the bearer check and before the handler; it reads the body (within the limit) to hash it and gives the same bytes on.
- The signature check uses `ring` (in the tree). A replay fails at step 2; a daemon restart forgets all challenges.
- A header on a request that needs none is checked all the same and refused when wrong. Without a Gateway key (the window, an agent) the header is nothing: it is not read and uses nothing up.
- `voice`: a spoken yes from a Remote session never allows a card of 9.2 A, in `full` too (`resolve_spoken` returns false for a remote socket). Such a call is not asked about out loud: its card goes up and KAgent says "It is on your phone: confirm it there."

### 9.5 The phone's side

The Step-up key: P-256, purpose sign, digest SHA-256, `setUserAuthenticationRequired(true)`, `setUserAuthenticationParameters(0, AUTH_BIOMETRIC_STRONG or AUTH_DEVICE_CREDENTIAL)`: timeout 0 means **every single signature** needs the owner. It is used through `BiometricPrompt` with a `CryptoObject` holding the `Signature`, both authenticators allowed (a fingerprint or the device PIN). A phone without a screen lock cannot be paired; when the lock is removed later Android destroys the key, and the app says "Step-up no longer works on this phone: pair it again."

What the app does, in order:

1. It sends the request. On 403 `step_up_required` it keeps method, target and body **as bytes** and asks for the challenge (9.3) over the same connection to the Gateway.
2. Before the prompt it shows what will be signed. An approval: the sheet drawn from `content` (tool, `summary`, `reason`, the whole `input`, the preview, whether it runs as root or deletes) and the decision in words; "Always allow" says that it holds from now on. A request: what the owner changed, in the app's own words, from the body it is going to send.
3. It builds the statement itself (9.3): its own machine id and device id, the kind, `<requestId>` or `<METHOD> <target>`, the decision or `-`, the SHA-256 in lower case hex of the `content` bytes or of its body bytes, and from the answer only `nonce` and `expires`. The text must equal `statement`, byte for byte; else it stops with the sentence of 9.3.
4. The prompt; then `SHA256withECDSA` over the UTF-8 bytes of the statement.
5. The same bytes again with `X-KAgent-Step-Up: <challengeId>.<signature>`: the DER of the signature in base64url without padding, no space, once. For an approval that is `POST /api/approvals/<requestId>` without a query and with the decision that was signed. At most once: a try uses the challenge up, whatever the answer.

| Answer | What the app does |
|---|---|
| 2xx | done |
| 403 `step_up_expired` | asks a new challenge and shows the prompt again, once by itself |
| 403 `step_up_unknown` | the same (the connection or the daemon was new); after a second one it stops: "The machine did not know this confirmation. Try again." |
| 403 `step_up_mismatch` | an approval: reads the cards again and shows the card as it is now, "This request changed. Look at it again."; a request: stops with the same words |
| 403 `step_up_bad_signature` | stops: "Step-up no longer works on this phone: pair it again." |
| 404 `not_found` (an approval) | closes the sheet: "This was answered already." |
| 429 `slow_down` | waits `Retry-After` seconds and says so; no prompt before |
| 403 `device_revoked` | the phone was removed (`remote-app.md` 3.1) |
| the connection breaks after step 5 | never sends it again by itself: reads the state and says what is known |

A cancelled prompt sends nothing; the challenge ends by itself. The three wrong answers count as failures (8.4), so the app never tries in a loop. `remote-vectors.json` has one whole Step-up of each kind and the refusals (`remote-app.md` 3.3).

## 10. Revoke

### 10.1 Who and how

`DELETE /api/remote/devices/:id`: from the window, or from **any** Remote session, for any device, itself included. It is the only change of remote access a Remote session can make. It needs **no Step-up**: revoking must be quick and gives nobody anything. 404 for an unknown or revoked id.

In this order:

1. The device is taken out of `remote-devices.json` and put under `revoked` (written to disk first). From here the daemon answers its requests 403 `device_revoked`, also when the Gateway does not know yet.
2. Its Step-up challenges, socket tickets and push address are forgotten; an approval it was about to give is refused.
3. The daemon closes its `/ws` and `/live` sockets (close code 4003, "revoked").
4. The Gateway gets the new list and `drop`: a new handshake fails, every open connection is closed.
5. The work it started is stopped (10.2).
6. The audit line, the event `remoteChanged`, and a notice in the window when it was not done there.

Steps 1 to 4 take **less than a second** from the request. The answer is `{revoked: id, stoppedTurns, stoppedRuns}`. If the Gateway does not confirm `drop` within a second, the control connection is closed, which lets nobody in (6.3). The cause is `window`, `device:<id>` or `failures`.

- **A device that revokes itself**, or is unpaired by its tenth failure, gets its answer first: steps 1 to 3 as above, then the work is stopped for at most 500 ms, then the Gateway is told. A connection of a device that is out has 300 ms at the Gateway to end the answer or the close frame that is on its way; no new request is taken on it.
- **A request that is running** when its device goes out is dropped where it is and answered 403 `device_revoked` (401 `gateway_key_refused` when the key ended, 403 `remote_off` when the mode did): the daemon checks the device before the handler and holds the handler to the device's stay while it runs. The revoke waits for those handlers (500 ms at most) before it stops the work and answers, so nothing of that device changes state after the answer. Known limit: work a handler had already given to a thread or a task of its own, a file being written, ends by itself.
- Whether the asking phone is still Paired is judged under the same lock that changes the list: of two phones that revoke each other at once, one does; the other gets 403 `device_revoked`.
- The revoke goes on when the asker goes away in the middle.
- **The list cannot be written** (a full disk): the device is out all the same, in memory, and steps 2 to 6 happen; the answer is 500 and says that the phone would be back after a restart, and to end the Gateway key. The next change of the list that is written writes it too.
- `DELETE /api/remote/key` takes the same way for every device: the key first, then the stays, the connections and the work.
- **Mode `off` is no revoke**: saving it closes the control connection and every connection and socket of every device at once (within a second), and stops nothing else. The turns and runs a device started go on and stay its own: a revoke, or the end of the key, stops them later. The devices stay paired.

### 10.2 Whose work it is

New: a turn knows the device that started it. `startedBy: {device, name, remoteSession}` is set from the remote origin and is kept in memory with the running turn, in `lastTurn` of the session (so the app can show it) and in the audit records. A subagent, a coder run and a background command keep it too, and the turn that their end wakes has it. So do a workflow run and a comparison, on disk: behind their workers, their questions and the turn their report wakes.

- **Started by a device**: a turn begun by its message, retry, investigate, comment or voice; what that turn starts in turn (subagents, background commands, the turn a finished background command wakes); a workflow run, comparison, desk plan or build, session review, training run, task run or security check it started by hand; the desk plan that begins because it made a ticket ready, changed a planned one or asked for the self queue; a screen watch; a tool call through `/api/ui/tools/:name/call`.
- **Not**: a turn others started, also when the device wrote into it, answered its card or steered it. A message of the device that still waits in a queue is taken out.
  The turn goes on, but no signed call of it can pass any more (9.2): a card that waits for one is answered with a no, and every later one is refused without a card, also a yes at the window that crosses the revoke. The answer names the reason ("a phone
  that wrote into this work was revoked"); a new message of the owner starts a turn that is free of it. The same holds for a subagent the device wrote to, and for the workers of a run: these stay so until they end.
- Stopping a turn is what the Stop button does (the work of the conversation is paused, agent-loop.md H.2a); runs, training and task runs get their own stop. What is stopped is told: `lastTurn` `cancelled` with the error "the phone that started this was revoked"; a run and a comparison end `stopped` with the same reason; a training run has it in its log.
- **Counted**: `stoppedTurns` are the turns of a model that ran, a subagent's too. `stoppedRuns` are the workflow runs that were not over (a paused, parked or waiting one too), the comparisons (one each, with their candidates), the training run that is going, the task runs, the security checks, the screen watch, the coder runs (a desk plan and a session review are one) and the background commands. The workers of a run are counted with it. A subagent or a coder run that waited for a slot never starts and is not counted. A tool call of `/api/ui/tools/:name/call` ends with its request (10.1) and is not counted.
- **No work begins behind the revoke.** Whoever starts work for a device asks whether the device is out under the lock the search for its work takes, or after the work is in the list the search reads. The stay of the device ends before the search.
- **A task**: the run that a device started by hand is stopped; the task, its schedule and the runs its schedule starts stay, also when the device made the task. "Run now" of the window and of a device before the task began: the window's; a task that was due at that moment: its schedule's.
- **After a restart of the daemon** no turn runs. A workflow run or a comparison of a device that is not Paired any more, or without a Gateway key, is stopped at the start; the others belong to their device again.
- A training run that a device started and that was paused, and then resumed at the window, is the window's. A media job (`media.md` section 9.2) is not attributed: its turn is stopped, a job that was queued goes on.
- **A plan that a signed Start queued** (`/tickets/:key/desk/start`) is the device's: the record in the desk's queue keeps it (`startedBy`), and the plan the queue starts later is its work. A revoke takes a record that waits out of the queue, and the ticket says so; the plan that runs is stopped, counted and not tried again. After a restart such a record starts nothing until the paired devices are known, and goes when its device is out. A ticket the owner queued himself stays his, also when the device presses Start on it.
- A Go of a device at `workflows.maxRuns` does not wait for a free run (`factory.md` section 12.7): the queue would start the build later, with no device behind it. It is refused with the engine's words.
- An allowance **for the conversation** (`allowSession`) that the device gave ends with it: such a card needs no Step-up, so it may not outlive the phone. The same allowance given at the window stays.
- What the device **left behind** (a task, a hook, a rule) is not undone: each needed a Step-up and has its audit line. The answer of a revoke at the window links to these lines.

## 11. Push

`remote-app.md` section 4. The daemon sends the wake-up, not the Gateway; the Firebase credential is never given to the Gateway or the phone.

## 12. The app

`remote-app.md`.

## 13. Audit

One new `kind`, `remote` (`config.md` section 6), session `owner`. `data` has `event` and what the table says; `device` is `{id, name}`. Never in it: a key, a hash of one, a code, a proof, a signature, a nonce, a push address, a query string, a body. A source address is written only where the table says so.

| `event` | More data | When |
|---|---|---|
| `keyIssued` | | 6.1 |
| `keyRevoked` | `stoppedTurns`, `stoppedRuns` | 6.1, 10 |
| `settings` | `mode`, `address`, `port`, `changed: [key]` | a save of 3.2 |
| `started` | `mode`, `address`, `port`, `fingerprint`, `public: bool` (true: the warning of 4.5 was logged) | each `hello` |
| `stopped` | `status` (`null`: not known at that moment), `sentence` | the Gateway ended, was lost, or was cut off by a new key or new settings |
| `pairingCode` | `expiresAt` | a code was made |
| `paired` | `device`, `source` | 7.3 |
| `pairingRefused` | `code`, `wrong` (how many so far), `source` | `wrong_code`, `wrong_key`, `locked`, `conflict` |
| `pairingRefused` | `code`, `count` | `no_code`, `invalid_input`: at most one line a minute per code |
| `pairingClosed` | `cause`: `paired`, `expired`, `ended` (by the owner, or the window went out of sight), `replaced`, `locked`, `lost` (the Gateway or its listener) | a code ended |
| `refusedHandshakes` | `count`, `sources`, `since` | at most one line a minute, never one per try |
| `sessionOpened`, `sessionClosed` | `device`, `remoteSession`; on close `requests` (`null`: the Gateway went away before it said), `seconds` | 8.1 |
| `apkDownload` | `device`, `remoteSession`, `versionCode`, `bytes` | a download of the APK began (8.5): the whole file or the range that was asked for |
| `request` | `device`, `remoteSession`, `method`, `route` (the pattern, `/api/tasks/:id`), `status` | each remote request that is not a `GET`; reads are only counted |
| `refused` | `device`, `route`, `code`; `method` for `machine_only` | `machine_only` (instead of a `request` line), `device_revoked`, `unknown_device` (`device` is `null` for a header that is no device id: its text is not written down) |
| `refused` | `code`, `count` | `gateway_key_refused`, `remote_off`, `forbidden` (no device is known): at most one line a minute per code, `count` says how many it stands for |
| `stepUp` | `device`, `remoteSession`, `given: bool`, `code?`, `subject` (request id, or method and pattern); for an approval `tool` and `digest` (not for a request: a short secret in a body could be guessed from its hash) | each check of 9.4; a challenge that was asked has no line |
| `revoked` | `device`, `cause`, `stoppedTurns`, `stoppedRuns` | 10 |
| `pushAddress`, `pushFailed` | `device`; `status` | `remote-app.md` 4 |

Records that exist gain, only when a device is behind them: `toolCall`, `change`, `undo`, `worklog` and `seccheck`: `remote: {device, name, remoteSession}` beside their `origin`; `approval`: the same and `stepUp: true|false`, with `via` still `click` (or `voice`).

```json
{"seq": 812, "ts": "2027-01-10T19:02:11.004Z", "kind": "approval", "sessionId": "s1",
 "data": {"requestId": "...", "tool": "package", "summary": "upgrade 3 packages", "decision": "allowOnce", "via": "click",
          "remote": {"device": "d_1a2b3c4d", "name": "Pixel", "remoteSession": "rs_5e6f7a8b"}, "stepUp": true}, "prev": "...", "hash": "..."}
```

## 14. Packaging

`scripts/install.sh` (ticket 03 amends `install.md` sections 2 to 5 with this):

- The release gets `bin/kagent-gateway`, with the same commit stamp and checks as `bin/kagentd` (`kagent-gateway --version`). The only commands are `kagent-gateway run`, `--version`, `--help`; it takes no setting, address or key as an argument.
- The user unit `$XDG_CONFIG_HOME/systemd/user/kagent-gateway.service` is written and left **disabled and stopped**. An update restarts it only when it was running, with the daemon. It is part of the record of a switch and is put back like the daemon's unit; an update changes its `ExecStart=` line and keeps every other. A unit that does not have the one line `ExecStart=<folder>/kagent-gateway run` is refused. There is no link in `~/.local/bin` and no container.

```
[Unit]
Description=KAgent Gateway (remote access)
After=kagentd.service

[Service]
ExecStart=<release>/bin/kagent-gateway run
Restart=on-failure
RestartSec=10
RestartPreventExitStatus=10 11 12 13 14 15 16 17 18 19 20 21 22 24 25 27
NoNewPrivileges=yes
UMask=0077
MemoryMax=512M
TasksMax=128

[Install]
WantedBy=default.target
```

- `--uninstall`: `disable --now`, the unit and the program removed. `<config>/gateway/`, `gateway-key.json` and `remote-devices.json` are config and stay, as all config does; the script says so and names the button that revokes the key.
- The Gateway finds the daemon as the `kagent` command does: `127.0.0.1:7878`, or `KAGENT_PORT` under `KAGENT_HOME` (tests).

### 14.1 Publishing the app: the owner's step

Signing is the owner's alone. The key is in no file of the repository, no script takes it or its password, and neither the daemon nor the Gateway knows it. Agents build unsigned or debug APKs for tests only.

`scripts/install.sh --with-apk <file.apk>` puts the APK and the sidecar beside it (`<file>.json`) into the release. It is refused before anything is changed unless the sidecar has exactly the fields of 8.5, names HEAD of the checkout, and has the size
and the SHA-256 of the file. A release is never changed later: one that was installed without an APK gets none, so the APK is built first and installed together with the programs of its commit.

`scripts/describe-apk.py <file.apk>` writes that sidecar. It reads the version with `aapt2` and the signing certificate with `apksigner` (the newest build tools under `$ANDROID_HOME`, or `--build-tools <folder>`). It refuses an APK that is not signed or has more than one
signer, one signed with Android's debug key, another application id than `org.kagent.app`, uncommitted changes, and a commit that is on no remote branch. The APK does not name its commit itself: build it from the checkout the script looks at.

```
cd <checkout> && git status --short && git branch -r --contains HEAD    # nothing changed, and the commit is pushed
# versionCode in android/app/build.gradle.kts is higher than the one on the phone
export ANDROID_HOME=$HOME/Android/Sdk
(cd android && ./gradlew clean :app:assembleRelease)
$ANDROID_HOME/build-tools/36.0.0/apksigner sign --ks <your key store> --out $HOME/kagent.apk \
  android/app/build/outputs/apk/release/app-release-unsigned.apk        # asks for the password
scripts/describe-apk.py $HOME/kagent.apk                                # writes $HOME/kagent.json
cargo build --release -p kagentd -p kagent-gateway && (cd web && pnpm build)   # the same commit
scripts/install.sh --with-apk $HOME/kagent.apk --restart
```

The first time, the key store is made with `keytool -genkeypair -keystore <your key store> -alias kagent -keyalg EC -groupname secp256r1 -validity 10000`, outside the repository, with a backup: without it no update can ever be installed over the app.
The first install on the phone is by hand: `adb install $HOME/kagent.apk`.

## 15. What is not built, and what is left open

### 15.1 Not built

A web page through the Gateway, accounts, passwords, TOTP, cookies and a 12-hour lifetime, CSRF tokens, a trusted reverse proxy or tunnel service, a container image, a loopback mode; iOS; a second owner or a read-only device; pairing away from the home network; hardware attestation of the phone's keys (the app checks its own keystore, the daemon does not verify that claim); renaming a device.

### 15.2 Known limits, said plainly

- **A stolen unlocked phone** reads every conversation and can start turns until it is revoked. In the permission modes `trusted` and `full` a turn does unprivileged work without a card, so without a Step-up, exactly as in the window. The page says this next to the mode.
- A program that runs as the owner can read `<config>/token` and act as the window, pairing included (`token-guard.md` section 5). The desktop notification of 7.3 is what shows it.
- A compromised Gateway reads and sends what the phones can. It cannot give a Step-up.
- Firebase learns that and when a phone was woken, never why.
- Behind a relay or a router that hides the source, phones and strangers share one address and so the 10 handshakes a second and the 64 places of 8.3 and 8.4: a flood there makes a phone try again, and connections that are open go on. Nothing shuts it out for longer than the flood lasts.

### 15.3 Only the owner can verify

A real phone (keystore, StrongBox, the prompt, a locked screen), real Firebase, a VPN with a relay, mode `public` at a real address, real audio, the signing key and the first install.

## 16. Tests and scenarios

`scenarios.md`, the sections `S-remote-02` to `S-remote-26`, one for each ticket. No test needs a network, a phone, root or a key: the listeners are on loopback under `KAGENT_HOME`, certificates and P-256 keys are made in the test, Firebase is a stand-in.

## 17. Where the owner's decisions are

| Decision | Section | Decision | Section |
|---|---|---|---|
| D1 separate Gateway, daemon on loopback | 1 | D11 Gateway key, remote in the audit | 6.1, 6.2, 13 |
| D2 the app only | 1, 8.2 | D12 pass-through and refused routes | 6.4, 8.2 |
| D3 native Kotlin and Compose | `remote-app.md` 1 | D13 revoke and nothing else | 3.2, 3.3, 6.4, 10.1 |
| D4 every view, voice last, no Overlay | `remote-app.md` 5, 7 | D14 revoke ends all at once | 10 |
| D5 all the window can | 6.2, 6.4 | D15 counts, waits, unpair, lock | 7.4, 8.4 |
| D6 Step-up in every mode | 9 | D16 push, empty wake-up, deep links | `remote-app.md` 4 |
| D7 one owner, a key in the phone | 7.3, 15.1 | D17 follows the phone's lock | 8.1, `remote-app.md` 2 |
| D8 mutual TLS, QR, own certificate | 5, 7 | D18 what the phone keeps | `remote-app.md` 2 |
| D9 the modes | 4 | D19 packaging | 14 |
| D10 pass-through proxy only | 5.5 | D20 the APK | 8.5, 14.1, `remote-app.md` 6 |
