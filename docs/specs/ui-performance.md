# Spec: the speed of the web UI (v0.0.3, "A snappy web UI")

Owner's words: "optimise the web UI so it will be snappy and not laggy". Web only (`web/`, `scripts/`); the daemon
sends what it sends. Read with `shell.md` (the page frame and its scroll containers) and `work-windows.md` (the side pane,
which draws the transcript too).

## 1. What there was

- The answer being written is `store.streaming[session]`. Every streamed piece was a `patch()` of the whole store, and
  `useStore()` returns the whole store to its 58 callers: the chat, the sidebar, the title bar, the work panel and every
  open view re-rendered on every piece. The chat re-rendered every stored message (`Bubble` was not memoised) and parsed the
  markdown of each again, and then the answer being written from its first character.
- One piece, one render: a model that sends 300 pieces made 300 passes over the conversation.
- The conversation was one DOM list of every message; the end of it scrolled into view (smooth) on every piece, also when the
  owner had scrolled up to read.
- On 2026-11-28 the page hung and ran out of memory on a table row cut mid-stream (`scripts/test-markdown.sh` now renders
  every prefix of an answer). It is the same fact seen from the other side: the whole answer is parsed again per piece.

## 2. What is measured (`scripts/perf-web.py`)

A long conversation from the mock (400 messages: short ones, long markdown with tables and code blocks, tool cards, images as
placeholders) is opened in headless Chrome, then a 6000 character answer (a table, two code blocks) is streamed through
`window.__emit` in 300 pieces, one every 16 ms. Recorded through the DevTools protocol (`Performance.getMetrics`,
`Tracing`, `HeapProfiler`):

| Measure | How |
|---|---|
| first render | from `Page.navigate` to the last message in the DOM (or, windowed, the last window) |
| script + layout per piece | `ScriptDuration + LayoutDuration + RecalcStyleDuration` before and after each `__emit`, the median over the 300 |
| long tasks | tasks over 50 ms during the stream (`PerformanceObserver`, `longtask`) |
| frames dropped | frames over 25 ms between `requestAnimationFrame` callbacks during the stream |
| heap | `JSHeapUsedSize` before the stream, after it, and after `HeapProfiler.collectGarbage` |
| DOM nodes | `Performance.getMetrics` `Nodes` after the first render and after the stream |
| view switch | to Alerts and back to the chat: until the last message of the conversation is drawn again |
| renders per piece | a counter `window.__renders` per component, which exists only in a build with `--mode perf` (`__RENDER_COUNT__`; a normal build compiles it out). Components counted: App (the title bar is in it), Chat, Bubble, StreamBubble, Markdown, MarkdownBlock, Sidebar, WorkPanel, Toasts |

The timings vary with the load of the machine: a timing budget is judged on the best of 3 runs. Structural numbers (renders,
DOM nodes, the equality of markdown) are exact and judged on every run.

## 3. The techniques and why

1. **The answer being written has a store of its own** (`stream.ts`). A piece is not a `patch()` of the main store, so no
   `useStore()` caller hears it; `StreamBubble` alone subscribes. The conversation, the sidebar, the title bar, the work panel
   and the toasts are not rendered by a piece. Stored messages are memoised by identity (`React.memo` on `Bubble` and the
   list item); a reload of the finished history (`openSession` at the end of a turn) keeps the identity of a message that did not change.
2. **A piece is applied once per frame.** Pieces are collected in a buffer and applied by one `requestAnimationFrame`
   (a 100 ms timer is the fallback where frames stop, a hidden tab). Nothing is dropped or reordered: the buffer is applied,
   in order, before `messageAppended`, `turnFinished` and every event that reads the text, so the text at the end of a turn is
   the concatenation of the pieces however the frames fell.
3. **Markdown is rendered in blocks** (`markdownBlocks.ts`). The text is split at the blank lines outside a code fence (a
   blank line never occurs inside a table, a list or a quote: the parser ends those at it). Each block is its own memoised
   component keyed by its text, so while an answer streams only the last, open block is parsed again. The result is the same
   as parsing the whole text: `scripts/test-markdown.sh` compares them for every prefix of the sample answers. Parsed blocks
   go to a small cache (400 entries, 2 MB of text) keyed by the block's text, so a conversation opened again does not parse again.
4. **A long conversation shows what is near the screen** (section 4).
5. **Follow the end, but only while the owner is there.** A scroll handler (passive, read in a frame) sets `stuck` when the
   end is within 80 px. Growth of the answer or a new message scrolls to the end only when stuck (or when the owner just sent
   a message). No smooth scrolling per piece.
6. **Reserved sizes.** A message image has its `width` and `height` from the stored `ImageRef` (`aspect-ratio`), so the
   placeholder and the picture are the same size; a code block is not re-measured (a block that is complete is not rendered
   again), and a block being written grows only at its end.
7. **No work while hidden.** A view that is not shown is not mounted, so it has no timer, observer or subscription. The
   transcript's observers (the size of the window's items) are disconnected on unmount.
8. **A view hears only the keys it reads** (`storeTracked.ts`). `patch()` replaces the whole store, and `useStore()` used to return
   it to its 77 callers, so every change (a ticket, a run, a change record, a task) rendered the open view and the sidebar, also when
   the view read none of that key. `useStore()` now returns a proxy over the live store that records the keys read; the component is
   rendered again only when a recorded key's value differs (`!==`) from the one it last rendered with. Keys are only added, never
   forgotten (a key read in an event handler or by a child that was handed the store counts from then on), and the proxy reads the
   live store, so a handler never sees a stale value. No caller changed, no behaviour changed. Measured on Alerts, Changes, Tasks,
   Tickets and Runs (`countRender`): five events that bump a key the view does not read rendered it 5 times before and 0 after; an event
   of its own key still renders it (the check is not blind).

## 4. Windowing

Above 80 messages the list is windowed, without a dependency: `useWindow` keeps the measured height of each item
(`ResizeObserver` on the mounted items), an estimate (the mean of the measured, 120 px at first) for the rest, the prefix sums,
and renders the items that intersect the scroll area plus an overscan of 1500 px each side; two spacer elements stand for the rest.
At 80 messages or fewer everything is drawn as before (the whole list, no slot; a wrapper that takes no place), so short conversations
and every earlier test look as they did.

- **Scroll position.** The scroll position is kept when an item above the window is measured: the height difference is added to
  `scrollTop` (the browser's `overflow-anchor` does not see the spacer). On resize the heights are measured again by the observers.
- **Stick to the bottom** as in section 3.5; the streaming bubble is after the list, always drawn.
- **Jump to a message**: `window.dispatchEvent(new CustomEvent("kagent-jump-message", { detail: i }))` sets the scroll position to
  the item's estimated place (the window moves there), then aligns the item with `scrollIntoView` (its `scroll-margin-top` leaves
  24 px above it) for four frames while the items
  around it are measured, and the message is marked for about two seconds (`useMessageJump`). The context card calls it
  (context.md section 3), and the test uses it. A conversation of 80 messages or fewer is all in the page: each message stands in a
  wrapper with its index (`display: contents`, it takes no place), and the event scrolls it into view.
- **Find in the page (Ctrl+F)** finds only the messages that are drawn. This is the cost of windowing, accepted; a conversation of 80
  messages or fewer is complete. The cheaper alternative (`content-visibility: auto`) keeps find, but keeps all the nodes, which is
  what the node budget is against.
- **Copy across several messages** copies what is drawn; a selection that crosses the window's edge is cut at it. An item that
  holds the selection's anchor or focus is never unmounted (the window is extended to the selection).
- **Keyboard order.** The items stay in order in the DOM; the item that holds focus is never unmounted.
- **Screen readers.** The windowed list is a `role="feed"` (the ARIA pattern for a list that loads as it is read) with
  `aria-label="Conversation, 400 messages"`, and each drawn item is a `role="article"` with `aria-posinset` and `aria-setsize`, so a
  reader knows the list is longer than what it sees and where each message is in it. The messages that are not drawn are reached by
  scrolling (Page Down, the feed's own keys of the reader); the spacers are `aria-hidden`.
- **Once windowed, always windowed** for that conversation (until another is opened): the list does not change shape when the 81st
  message arrives and back. The change of shape at the 81st message remounts the 80 messages once (a tool card opened by the owner
  closes at that moment).
- **Estimates.** An item not measured counts as 160 px, a constant (a mean would move every spacer whenever one item is measured).
  A change of the height of an item above the screen moves `scrollTop` by the same amount, so what is on the screen does not move
  (the test scrolls up through unmeasured items 14 times: the worst move is under 1 px). The offset of the list's own padding (28 px)
  is not in the offsets: it is inside the overscan.

## 5. Budgets (`scripts/test-perf-web.py`)

The test builds the page with `--mode perf` (or takes `KAGENT_PERF_DIST`), checks the behaviour of the windowed list and the stream
(section 4: no jump on scrolling up, the end followed or left alone, selection and focus kept, a jump, order and the feed's labels,
a burst of 2000 pieces, frames that never come), then runs the scenario 3 times.

| Budget | Value | Measured after | Headroom | Judged on |
|---|---|---|---|---|
| script + layout per piece, median | 4.0 ms (the owner's floor) | 0.41 to 0.48 ms | 8x | best of 3 |
| long tasks over 50 ms during the stream | 0 | 0 | none (exact) | best of 3 |
| frames over 25 ms during the stream | 3 | 0 | 3 frames: a slow second of the other checkout | best of 3 |
| first render of 400 messages | 800 ms | 110 to 430 ms (load) | 1.9x of the slowest | best of 3 |
| switch back to the conversation | 40 ms | 4 to 6 ms | 7x | best of 3 |
| resize sweep: layout + style of one window size | 50 ms per step over 1600x900, 1200x820, 900x520, 700x600, 480x800, 360x640 and back (best of 2 passes) | 0.9 to 6.1 ms | 8x | best of 2 |
| heap growth after the stream and a GC | 15 MB (the owner's floor) | 0.4 MB | 37x | every run |
| DOM elements, 400 messages | 600 | 248 (4616 before) | 2.4x: the window holds about 20 messages, more when taller ones are on the screen | every run |
| renders per piece: App, Chat, Sidebar, WorkPanel, Toasts | 0 | 0 | none (exact) | every run |
| renders of the waiting line per piece | 0 (it is gone with the first piece; its own timer ticks once a second and renders nothing else) | 0 | none (exact) | every run |
| renders per piece: StreamBubble, Bubble, Markdown | 1.05 | 1.00 | the frame of a turn start | every run |
| renders per piece: MarkdownBlock | 1.25 | 1.02 | a new block starting | every run |
| renders of Alerts, Changes, Tasks, Tickets, Runs at 5 store changes that are not theirs | 0 | 0 (5 before) | none (exact) | `scripts/test-perf-web.py` (`other_views`) |
| markdown by blocks equals markdown whole | every prefix of the samples and 3000 random texts | equal | none (exact) | `scripts/test-markdown.sh` |

The timing budgets take the best of 3 runs because another worker builds and tests on this machine; the structural ones are exact.
A budget that is hit is a regression to look at, not a number to raise: raise it only with a measured reason in this table.
The test run, 5 times in a row after the last change, passed 5 times. It fails on the code before this work (checked: the old page has
no windowed list and the first check throws).

## 6. Numbers

Machine of the measurements: the owner's laptop, headless Chrome, with another worker building and testing in a second checkout
(so the timings move by a factor of two between runs). "Before" is the code as it was (commit 6188029: the render counter added, nothing else), three
runs of `scripts/perf-web.py`; "after" is this branch, runs of `scripts/perf-web.py` and `scripts/test-perf-web.py`, one column per step in
the order of the commits.

| Measure | Before (3 runs) | After the stream store (step 1) | After frames and blocks (step 2) | After windowing (step 3) |
|---|---|---|---|---|
| first render of 400 messages (ms) | 206, 396, 386 | 169, 424 | 161, 428 | 110, 157, 129, 193 |
| script + layout per streamed piece, median (ms) | 7.2, 5.9, 6.4 | 0.94, 1.01 | 0.87, 0.86 | 0.44, 0.48, 0.43, 0.41 |
| long tasks over 50 ms during the stream | 0, 4, 0 (longest 69 ms) | 0 | 0 | 0 |
| frames over 25 ms during the stream | 1, 22, 0 | 0 | 0 | 0 |
| heap growth after the stream and a GC (MB) | 0.4 | 0.4 | 0.4 | 0.4 |
| heap after the stream, before the GC (MB) | 16.8 to 31.1 | | | 3.6 to 4.0 |
| DOM elements of the conversation | 4616 | 4616 | 4616 | 248 |
| switch away / back (ms) | 10-19 / 55-62 | 53-58 back | 51-58 back | 5-9 / 4-6 |
| renders per piece | App 1, Chat 1, Sidebar 1, WorkPanel 1, Toasts 1, Bubble 402, Markdown 151 | StreamBubble 1, Bubble 1, Markdown 1 | the same, MarkdownBlock 1.02 | the same |

On this machine the cost of a piece was already small (a fast CPU, 400 messages of which 151 have markdown): the work per piece grew with
the length of the conversation (402 bubbles drawn again per piece, 151 markdown parses), the number of pieces per second and the
speed of the machine. What changed in kind is that it no longer grows with the conversation: the renders per piece are the same for 4 or
for 4000 messages. The heap growth after a collection was never a leak; the heap before the collection was (garbage of 400 parses per
piece). Step 1 is the stream store and the memo of `Bubble`; step 2 the frame buffer and the blocks; step 3 the window.

## 7. What is not verified

The owner's window (WebKitGTK in the Tauri app) and a real long conversation: everything above ran in headless Chrome against the
mock. Find in the page (Ctrl+F) finds only the drawn messages of a conversation over 80 messages: a stated cost. The pace of a
real model (50 to 150 pieces a second) is faster than the test's (one piece every 35 ms); the buffer makes that cheaper, not dearer
(the burst check sends 2000 pieces in one task).
