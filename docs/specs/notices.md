# Spec: notices as toasts (part of S43)

Milestone: `docs/milestones/v0.0.2.md` section 0, item 6. Built with S43
(`work-windows.md`), after S42 turned the header into a title bar.

Why: a provider error ("429 Too Many Requests") is one yellow line in the header today
(`App.tsx`: `<span className="notice">`). It cannot be closed, the next one replaces it,
and the title bar of S42 has no room for it.

## 1. The event

`AgentEvent::Notice` grows from `{level, text}` to:

```json
{"type": "notice", "level": "info|warn|error", "text": "...",
 "key": "provider:gemini:429", "sessionId": "...", "kind": "error|recovery|info"}
```

- `key`: what makes two notices the same one. Provider errors: `provider:<id>:<class>`
  with class `quota`, `key`, `busy`, `down`, `other` (the classes of `fallback_notice`,
  `compact/loop_side.rs`). Hooks: `hook:<name>`. A notice without a key is never merged.
- `kind` defaults by level: `error` and `warn` are `error`, `info` is `info`. The loop
  sends `recovery` with the same `key` when a provider that failed answers again
  ("Gemini answers again").
- `action`: `{label, path, body}`, optional: a button of the toast. Pressing it posts `body` to `path` of
  the daemon's API (a path under `/api/`); the toast closes when the answer is a success, and a refusal
  is shown as a notice of its own (`<label> failed: <message>`) while the toast stays. The reader's human
  check uses it: label "Open it", path `/api/web/reader/open`, body `{url}`, key `reader:check:<host>`
  (`web.md` section 9).
- `sessionId` when the notice belongs to a turn. An old client ignores the new fields.
- The page's own failures (`store.ts` `set({notice})`: "Todo list not saved") become
  local notices with `kind: "error"` and no key.

## 2. The stack (`web/src/components/Toasts.tsx`, `toasts.css`)

- Place: top right of the window, under the title bar, 12 px from the edge, above the
  content and under dialogs. In the widget layout (340 px): full width minus 8 px each
  side, at the top.
- A toast: an icon by level, the text (at most 3 lines, the rest behind "more"), a
  count chip "x3" when the same `key` came again, the time of the latest, and a close
  button (`aria-label` "Dismiss"). With `sessionId` that is not the open session: a
  link "Open conversation".
- Same `key` while its toast is open: the count goes up, the text and time are
  replaced, the toast moves to the top. No second toast.
- Lifetime: `error` stays until closed. `recovery` closes the open error toast of its
  `key` and shows itself for 6 s. `info` stays 6 s. Hover or focus holds the timer.
- At most 4 are shown; older ones fold into "2 more" (a click opens them). "Dismiss
  all" appears with 2 or more.
- The stack never takes the window (2026-12-05): at most 45 % of the window high, it scrolls inside itself, it leaves the 48 px rail free, and a toast's text is 2 lines in a window under 520 px high.
- Closed toasts are not stored; a reload starts empty. The last 20 notices of the
  session are in the work window's Activity tab (`work-windows.md`).
- Accessibility: the stack is `role="region"` `aria-label="Notifications"`; an error
  toast is `role="alert"`, the others `role="status"`; Escape closes the focused one;
  the close buttons are in the tab order; `prefers-reduced-motion` drops the slide.
- The header's `.notice` span and its rule go. Voice: an error toast is also said once
  per `key` in a live session ("Gemini is out of quota"), by the existing status line.

## 3. Tests

- Core: the classes of a provider error and their keys; a recovery after an error has
  the same key; none without a previous error.
- Web, headless (dark and light, 1200x820 and 340x460): two errors of one key are one
  toast "x2"; a recovery replaces it and goes after 6 s; an error stays; close; "Dismiss
  all"; the fifth folds; Escape; the header has no notice line.

## 4. A notice that changes state (v0.0.3, 2026-11-29; the model test, `models.md` section 17)

Two additions to the notice, both optional, so every toast above looks and behaves as before.

- `pending: true`: the toast shows a spinner instead of the level icon, has no timeout whatever its kind, is announced as `role="status"`, and
  is not written to the Activity log (nothing happened yet).
- `replace: true`: a notice with a `key` replaces the open toast of that key whatever its kind (the same slot, moved to the top), with count 1,
  instead of merging by key and kind. This is how the pending toast of a test becomes its success or its failure.
- `detail`: a second, smaller line under the text.
- `ms` is also read for an `error` toast (which stays until closed when it has none): the failure of a model test goes after 8 s.

A toast ends by its timer or its close button as before (`onEnd`). The page's own code may close a toast by key (`dismissKey`).

## 5. More buttons and a time (v0.0.3, 2026-11-30; the time tracker, `time-tracker.md`)

Two more optional fields of the notice, so every toast above looks and behaves as before.

- `actions: [{label, path, body}]`: more buttons after `action`. Each posts its `body` to its `path` like `action`; the toast closes when the answer is a success, and a
  refusal is a notice of its own while the toast stays. The question "You seem to be on KA-31 now. Switch the timer?" (key `tracker:switch`) has Switch, Stay and
  Not work; a break reminder (key `tracker:break:<rule>`) has Done, Snooze 10 min and Not now.
- `ms`: how long the toast stays, as the page's own `ms` (an info toast has 6 s without it). The question stays 10 minutes, a reminder 2 minutes.

## 6. The status line of a turn is drawn in the chat (v0.0.3, 2026-11-30)

The notice with the key `turn:<turnId>:status` ("Google Gemini answered 503: asking again (2 of 3)") is not a toast any more: the store keeps the
latest one of the running turn, and the place where the answer will appear shows it under "Waiting for <model>... <n> s" (`api.md` section 21). It
ends with the first `textDelta`, `reasoningDelta` or tool call and with `turnFinished`. The page ignores such a notice for the toasts, and it stays
in the daemon's log. The end of a turn that failed is drawn by the chat from `lastTurn`, not by a toast.

## 7. The desktop notice of a card: Open and Deny (v0.0.3, 2026-12-16; A-notify)

The desktop notice of a card raised while no window shows it (`footprint.md` section 8.6, `appwin/card_notice.rs`) gets two buttons when
the desktop's notification server offers them. The text is unchanged: the tool's name or "a plan", never the command, the path or the
summary.

- **The protocol** (the Desktop Notifications Specification, `org.freedesktop.Notifications` on the session bus; from documentation, not
  recorded): `GetCapabilities` lists `actions` when the server shows buttons; `Notify(app_name, replaces_id, app_icon, summary, body,
  actions, hints, expire_timeout)` returns the notice's id, `actions` being pairs of key and label; the signal `ActionInvoked(id, key)`
  says which button was pressed, `NotificationClosed(id, reason)` that the notice is gone; `CloseNotification(id)` takes it away.
- **Buttons.** `open` "Open" and `deny` "Deny". The daemon keeps the id of each notice with the id of the card it was made for.
  - Open: `AppWindows::show`, as the tray's Open: the window opens on the card. Nothing is answered.
  - Deny: the card route, once: `broker.resolve(<that card>, Deny {reason: "denied from the desktop notice"}, ApprovalVia::Click)`, as a
    click on Deny in the window. Only the card that notice was made for: the id of the signal is looked up, and the entry is removed at the
    first use, so a second Deny, a Deny for an unknown id and a Deny after the card was answered elsewhere do nothing.
- **Only the notification server presses a button.** A signal counts only when its sender is the unique bus name that owns
  `org.freedesktop.Notifications` (`GetNameOwner` at start; `NameOwnerChanged`, sent by the bus itself, when it changes). Any other
  sender's `ActionInvoked` does nothing. When the owner changes, the ids of the notices the old one showed are forgotten: they are not ours
  on the new server.
- **A server that hangs.** Every call to the bus (the connection, `GetNameOwner`, `GetCapabilities`, `Notify`, `CloseNotification`) waits
  at most 2 s; then the plain notice is sent, and the next card's notice is not held by the server.
- **No "Allow" button.** Any program of the owner's session can call the notification server or send a signal on the session bus, so
  a button press cannot be told from one that another program imitates. A deny that a program fakes only refuses a card; an allow
  would run a command nobody approved. Allow stays in the window, in voice and on Telegram (`agent-integration.md` section 10 item 3).
- **The card is answered elsewhere** (window, voice, Telegram, timeout): the notice is closed (`CloseNotification`) and its entry dropped.
  A notice the owner closed drops its entry too; the card keeps waiting.
- **A desktop without notice actions** (`GetCapabilities` has no `actions`, or the bus or the server is not there): the notice is the
  plain one of today, through `notify-send`, with no buttons. `KAGENT_NO_NOTIFY` (tests) sends nothing, as before.
- **Tests** (`appwin/card_notice/`): a fake notification bus, never the real session bus: buttons only with `actions`, the plain notice
  without; Deny denies that card once through the card route and only it; a Deny for another id, a repeated Deny and a Deny after the card
  was answered do nothing; Open opens the window and answers nothing; no button is "allow"; the notice is closed when the card is answered;
  a signal of another sender presses nothing and a new owner's ids are forgotten; a server that never answers gets the plain notice.

## 8. A button that opens a view (v0.0.3, 2026-12-18; the time tracker's review, `time-tracker.md` section 13.6)

A button (`action` or one of `actions`) whose `path` is not under `/api/` is a place of the window, not a request: pressing it opens that view
(`/time` opens the Time view) and, when `body.open` is text, the item of the view it names (the Time view opens that day, `YYYY-MM-DD`). Nothing is
posted, and the toast closes. A path that names no view does nothing.

## 9. What cannot be read in the owner's files (v0.0.3, 2026-12-30)

A guard in `settings.json` or `allow-list.json` that is misspelt or damaged (`config.md` section 2.1) is a `warn` notice with the key
`guard:<file>:<key>`. The daemon read the file before any page was there, so the notices are not sent once: `/ws` sends them right after
`hello` to every page that connects, as long as the problem is there. The same key is the same toast, so a page that connects again only
counts it up.
