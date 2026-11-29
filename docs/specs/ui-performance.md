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
| renders per piece | a counter `window.__renders` per component, which exists only in a build with `--mode perf` (`__RENDER_COUNT__`; a normal build compiles it out). Components counted: Chat, Bubble, StreamBubble, Markdown, Sidebar, TitleBar, WorkPanel, Toasts |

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

## 4. Windowing

Above 80 messages the list is windowed, without a dependency: `useWindow` keeps the measured height of each item
(`ResizeObserver` on the mounted items), an estimate (the mean of the measured, 120 px at first) for the rest, the prefix sums,
and renders the items that intersect the scroll area plus an overscan of 1500 px each side; two spacer elements stand for the rest.
At 80 messages or fewer everything is drawn as before (the whole list, no wrapper), so short conversations and every earlier test are
unchanged.

- **Scroll position.** The scroll position is kept when an item above the window is measured: the height difference is added to
  `scrollTop` (the browser's `overflow-anchor` does not see the spacer). On resize the heights are measured again by the observers.
- **Stick to the bottom** as in section 3.5; the streaming bubble is after the list, always drawn.
- **Jump to a message** (`scrollToMessage(i)`): sets the window around `i` first, then scrolls. Not used by a link today (no link
  names a message); it exists for the test and the next stage.
- **Find in the page (Ctrl+F)** finds only the messages that are drawn. This is the cost of windowing, accepted; a conversation of 80
  messages or fewer is complete. The cheaper alternative (`content-visibility: auto`) keeps find, but keeps all the nodes, which is
  what the node budget is against.
- **Copy across several messages** copies what is drawn; a selection that crosses the window's edge is cut at it. An item that
  holds the selection's anchor or focus is never unmounted (the window is extended to the selection).
- **Keyboard order.** The items stay in order in the DOM; the item that holds focus is never unmounted.
- **Screen readers.** Each drawn item has `aria-posinset` and `aria-setsize` (the container is a `role="log"`-less list of
  `article`s in the windowed mode), and the container has `aria-label="Conversation, 400 messages"`, so the reader knows the list
  is longer than what it sees. The messages that are not drawn are reached by scrolling; a reader that follows the keyboard scrolls
  the item into view by focusing it.

## 5. Budgets (`scripts/test-perf-web.py`)

The budgets are set from the "after" numbers with headroom, and are in the table of section 6 once measured. Floors from the owner's
item: median script + layout time per streamed piece under 4 ms; no long task over 50 ms during the stream; per piece only the
streaming bubble's subtree renders; heap growth after the stream and a forced garbage collection under 15 MB; DOM nodes for the
400-message conversation under a fixed number; time to first render and to switch views under fixed numbers.

## 6. Numbers

Machine of the measurements: the owner's laptop, headless Chrome, with another worker building and testing in a second checkout
(so the timings move by a factor of two between runs). "Before" is the code of commit 8b6e260 plus the render counter, three runs.

| Measure | Before (3 runs) | After | Budget |
|---|---|---|---|
| first render of 400 messages (ms) | 206, 396, 386 | | |
| script + layout per streamed piece, median (ms) | 7.2, 5.9, 6.4 | | |
| long tasks over 50 ms during the stream | 0, 4, 0 (longest 69 ms) | | |
| frames over 25 ms during the stream | 1, 22, 0 | | |
| heap growth after the stream and a GC (MB) | 0.4 | | |
| DOM elements of the conversation | 4616 | | |
| switch away / back (ms) | 10-19 / 55-62 | | |
| renders per piece | App 1, Chat 1, Sidebar 1, WorkPanel 1, Toasts 1, Bubble 402, Markdown 151 | | |

On this machine the cost of a piece is already small (a fast CPU, 400 messages of which 151 have markdown): the work per piece
grows with the length of the conversation (402 bubbles drawn again per piece, 151 markdown parses), the number of pieces per
second and a slower machine. The renders per piece are what the budget fixes exactly.
