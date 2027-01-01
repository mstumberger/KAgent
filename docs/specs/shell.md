# Spec: the shell - a router, back and forward, pages that resize, conversation actions (v0.0.3, H1 to H4)

Milestone: `docs/milestones/v0.0.3.md`. Stages H1 (the matrix), H2 (the router), H3 (layout and shared
parts), H4 (conversations). Owner's words: "in fullscreen some settings pages get wrecked: go over all
pages and make them consistent and resizable; introduce a router and forward/backward buttons that
behave like a browser; support the side mouse buttons"; "move sessions to a project, delete or archive
them". Read with `sidebar.md` (the sidebar and the title bar), `ui-settings.md` (the settings pages),
`notices.md` (toasts) and `api.md` (section 8, sessions).

## 1. What there was

- No router: the view, the settings page and the open conversation lived in the store; the URL hash
  (`#token=..&session=..`, `#view=settings&section=models`) was read once at load and never written. The
  browser's Back did nothing useful.
- Settings pages built one stage at a time, each with its own widths (860 px caps, a two-pane grid on Models,
  fixed-size dialogs); native `<select>` elements in 15 places next to the themed `Dropdown`.
- The sidebar row had a menu (Pin, Attach or Change folder, Detach, Delete) from S42. Delete asked nothing and
  could not be undone. There was no rename, no archive and no way to drag a row.

## 2. H2: the router (`web/src/router/`)

**Paths, not state.** The History API is enough: no router dependency (`web/package.json` has none and gets none).
The daemon already serves `index.html` for a path that is not a file; `/api/...` paths that match no route answer
404 JSON, never the page (section 7).

| Address | Place |
|---|---|
| `/` , `/chat` | the chat, the open conversation (a plain `/chat` is filled in to `/chat/<id>` once one is open) |
| `/chat/<session>` | that conversation |
| `/voice`, `/tasks`, `/time`, `/alerts`, `/changes`, `/security`, `/network`, `/system` | the view |
| `/security/network`, `/security/router` | the old place of the router form: replaced by `/settings/network` |
| `/tickets`, `/tickets/<KEY>` | the tickets view, with the ticket open in its pane |
| `/runs`, `/runs/<run>`, `/runs/<run>/<task>` | the runs view; a run; a task of it with its worker's tab shown |
| `/settings`, `/settings/<section>`, `/settings/<section>/<item>` | the settings page (a plain `/settings` is filled in with the page used last); `<item>` is a provider, a skill... opened in the page |

- A **place** is `{view, section, id, sub, session}`; `router/route.ts` turns a path into a place and back (pure, tested through the
  window by `scripts/test-shell-web.py`). An address that is not in the table is replaced (`replaceState`) by the chat; `/providers`
  and `/tools` (tabs before the settings screen) open their settings pages. `?app`, `?compact` and any other query string are kept on
  every address. A session id in an address is `[\w.:-]{1,128}`; the old `#session=` fragment takes hex ids only, as before.
- The store stays the owner of the state (`view`, `settingsSection`, `activeSession`, and the new `placeId` and `placeSub`: a settings
  item, a ticket key, a run and its task); `router/router.ts` mirrors it into the address, so no caller of `setView`, `openSession`
  or `showView` changed. Tickets and Runs read their open item from `placeId` and `placeSub`. A store change that makes a different place **pushes** an entry; a
  change that only fills an empty part of the place (the first conversation opened at load, the default settings
  page, a conversation opened after the last one was deleted) **replaces**. Not places, so no entry: tabs inside a
  card, a filter, a dialog, a menu, the sidebar collapsing.
- **The ticket.** `captureToken` runs first: a `#ticket=` fragment is removed with `replaceState` before anything else
  runs, then exchanged once for the token (section 10.4), which goes to `localStorage`; no route is read before that, so
  neither the ticket nor the token is ever in an address the router writes or in the history. A `#token=` fragment is
  refused since 2026-11-30 (section 10.4). The old fragments `#view=..&section=..&session=..` are read once, turned into
  a place, and replaced by its path.
- `ui show`, a toast's "Open conversation" and a task's "open the last session" go through the store, so they are
  history entries like the owner's own clicks.

### 2.1 Back and Forward

- Two buttons at the top of the sidebar after the sidebar toggle (section 10.2; they were in the title bar until
  2026-11-30): Back and Forward (`aria-label`, ids `nav-back` and `nav-forward`, disabled when there is nowhere to go,
  `title` "Back to Settings: Models"). The widget layout has no sidebar and no buttons; the keys and the mouse buttons
  work there too.
- `Alt+Left` and `Alt+Right` (not while a text field has the Alt+arrow of its own: they always win; text fields
  have no Alt+arrow). The mouse's side buttons: `mouseup` (and `pointerup`, where a browser sends no mouse events for them; one
  press acts once) with `button` 3 (Back) and 4 (Forward) and `preventDefault`. Their `mousedown`, `pointerdown` and `auxclick` are
  stopped in the capture phase, so the browser does not also navigate and a menu does not take the press for a click outside (which
  would close it before Back could).
- The app keeps a mirror of the stack (`{idx, entries: [{path, label, scroll}]}` in `sessionStorage`, restored on
  reload) because the History API cannot say whether Forward is possible. `history.state` carries the index of
  its entry.
- **Overlays close first.** A dialog, a menu, a popup or a sheet registers itself (`useOverlay(open, close)`). Back
  (button, key or mouse button) closes the topmost one and does not change the place. This is done by the app's own
  Back, not by a history entry per overlay: an entry per open menu would cost an entry per menu opened and race with
  a pick that navigates. A browser's own Back (outside the app window) closes every overlay and then changes the place.
- **Scroll** of a page is kept per entry: the element marked `data-scroll-root="page"` (the page frame, section 4)
  is recorded on scroll and put back after a Back or Forward once its content is tall enough (tried for 2 s); a new place starts at the
  top. The stack mirror is capped at 200 entries (a browser keeps 50).
- A history entry the page makes without a user gesture is skipped by a browser's Back (its history-manipulation intervention); every push
  here follows a click or a key of the owner, so none is skipped. Headless suites click with real mouse events for the same reason.

## 3. H1: the matrix (`scripts/shell-matrix.py`)

On the shared test library (`picker_web_lib.py`): every view and every settings page at 2560x1440, 1920x1080, 1200x820, 700x500
and 340x460 (the widget size, only for what the widget shows: the widget is its own layout, `Overlay.tsx`, so the
cell is the widget itself), dark and light. Screenshots go to `/tmp/kagent-v003-shell-shots/<run>/`. Measured per
page and size, as findings:

| Finding | Meaning |
|---|---|
| `h-overflow` | the document is wider than the viewport (`scrollWidth > clientWidth`) |
| `wide-child` | an element wider than the viewport, or wider than its scroll-less parent, outside a scroller made for it |
| `main-width` | the page's main column leaves more than 40% of a window of 1200 px or more empty, or is wider than 1600 px (the plan's caps), outside the two-pane pages |
| `cut-off` | an element whose text or box is clipped (`overflow: hidden` with `scrollWidth > clientWidth`) without an ellipsis, or a control (button, input, row) partly outside the viewport |
| `nested-scroll` | a scroll container inside a scroll container, both scrolling |
| `native-select` | a native `<select>` |
| `stretch` | (2560 px, added with that size) on a window 2000 px wide or more, a paragraph, a list item or a text field wider than 1000 px outside code and tables: a line that long is not read and a field that long is not filled |

**A page is measured when it is settled** (the matrix once found a native select on the Local models page in one run and not in the next):
`shell_matrix_lib.settle` waits until no request of the page is on its way and none ended in the last 400 ms (the page counts its own
`fetch` calls from before its first script), then until the layout is the same on three reads. The data of every page is fixed by the
matrix: the Local models page is given a view with Ollama running (`data()["local"]`), because without one the answer came from the real machine
(a test daemon probing 127.0.0.1:11434) or, when port 7878 is busy, from the stand-in's "not running", and the Find card with its
"Sort by" control was on the page in one run and not in the next. The matrix with the old `<select>` fails on every run.

The result is the table in section 8 (written by the first run, before any product change). `--out after` writes
`after/`; the run is a test in `scripts/test-shell-web.py` and fails on any finding.

## 4. H3: layout rules and shared parts

Rules, written once (CSS in `web/src/styles/shell.css`, parts in `web/src/components/page/`):

1. **One page frame** (`.page`, the class the plain views had already; `components/page/Page.tsx`): fills the area beside the
   sidebar, scrolls on its own (`data-scroll-root="page"`), is the only scroller of a page, and holds the content in a column, centered
   by its own padding. The column is `min(100%, 960px)` for forms and reading, `min(100%, 1600px)` with `wide` for a page with a real
   second pane. A settings page is `SectionPage` in the same column (header and body alike), `wide` for Models, Skills and Memory; Changes
   is a `wide` `.page`; Runs, Tickets and Voice are pane layouts capped at 1600 px and centered. Nothing has a fixed pixel width except
   icons.
2. **Two panes** split at a divider (kept per page where one exists today) and stack under 900 px.
3. **One page header** (`PageHeader`; `SectionPage` draws the same title, line and actions): h2 for the title, a one-line
   description, and the page's actions on the right, wrapping under the title when narrow.
4. **One form row** (`FormRow`) and **one card** (`Card`) are the `Row` and `GroupCard` of `settings/ui.tsx`, re-exported by
   `components/page/Page.tsx`: the plain views use the same parts as the settings pages, nothing was duplicated.
5. **Tables and code scroll inside their card** (`.scroll-x`); the page never scrolls sideways. Long words wrap
   (`overflow-wrap: anywhere`) or end in an ellipsis with a `title`.
6. **Dialogs**: `min(92vw, 720px)` wide, `max-height: 86vh` with their own scroll (the dialog is the one scroller
   while it is open).
7. **No native `<select>`**: the existing `Dropdown` (`settings/Dropdown.tsx`) in its place, with its keyboard behaviour.
   `settings/Select.tsx` takes a select's `<option>` children and an `onChange` that reads `e.target.value`, so the 33 selects of the
   tree changed one tag (and an `<optgroup>` becomes the option's dim hint); the last eight (Jira, the workflow step form, the New run dialog, the run page, Coders, the token expiry) changed with the dropdown check. The rule is kept two ways: the matrix's `native-select` finding (the pages it opens, including Coders, Time tracker, Workflows, Training and Outside agents) and `shell_matrix_lib.native_selects_in_source()`, run first by `test-shell-web.py`, which fails on any `<select` in `web/src` outside `settings/Select.tsx` and `settings/Dropdown.tsx`: the New run and step dialogs are not opened by the matrix, only the source check covers them. The settings jump (`.settings-jump`, under 900 px) is a `Dropdown`. The trigger has `value` and the options
   `data-value` (what the headless suites read and click).
8. No nested scroll containers on a page: a list inside a page frame grows with the page; a pane that must scroll on
   its own (a transcript, a diff) is a page of its own (the frame is `overflow: hidden` there, `.fill`).

No visual redesign beyond what these rules need, and no change to what a control does. The order the pages are
fixed in is the order of the table in section 8.

## 5. H4: conversations

**What was there** (S42): the row menu with Pin, Attach or Change folder, Detach folder and Delete (no confirm, no
undo), `PUT /api/sessions/:id/project` and `/pin`, `DELETE /api/sessions/:id` (cancels a running turn and deletes the
subagents; its images folder goes with it, `session.rs` `delete`). Extended, not duplicated: `SessionRow.tsx` and
`sidebar/store.ts`.

- **Menu** on a row (the `...` button, a right click, the menu key and `Shift+F10`): Rename, Pin, Move to project (a second
  menu: the projects of `GET /api/projects` and the folders conversations already use, a check on the current one, and "No project"),
  Attach folder (the S42 item that takes a typed path, kept), Detach folder, Archive or Unarchive, Delete. `F2` renames and `Delete`
  deletes the focused row. Pick Move to project and the keyboard needs no drag.
- **Rename**: the row's title becomes a text field (Enter saves, Escape cancels, a blur saves); 1 to 120 characters.
  `PUT /api/sessions/:id/title {title}`; the title the owner chose is never replaced by the automatic one (the
  automatic title only replaces the placeholder; `renamed` in the meta keeps both the quick title and the model's, also one that was
  already on its way).
- **Move**: the existing `PUT /api/sessions/:id/project {path}`; "No project" is `{path: null}`. A conversation with
  history gets an info toast "The next turn works in <folder>". **Drag** a row onto a project heading (or "This
  machine" for none) moves it with the same call; the heading is highlighted while a row is over it. The keyboard
  way is the submenu.
- **Archive**: `archived: boolean` in the session's meta (`#[serde(default)]`, so old sessions are not archived);
  `PUT /api/sessions/:id/archive {archived}` answers the meta and sends `sessionMetaChanged`; 409 while a turn runs
  ("the conversation is running: stop it first"). An archived conversation leaves the list and stands in a collapsed
  "Archived (n)" group at the foot of the list, in Projects and in Recent (its rows have Rename, Unarchive and Delete). The search
  leaves archived ones out unless its "Archived" filter button is pressed. An archived conversation can still be opened.
- **Delete with undo**: no confirm. The row is hidden at once and a toast says "Deleted <title>" with **Undo** for 10 s.
  When the toast ends (the 10 s, or the owner closing it) the page calls `DELETE /api/sessions/:id`; Undo cancels
  that and shows the row again. If the open conversation is deleted, the next one opens (a replace, section 2). The
  daemon refuses a running conversation with 409 `conflict` ("the conversation is running: stop it first") for the
  archive and for this delete; the row comes back and the reason is a notice. The daemon deletes the log, the meta, the
  images folder and the subagent conversations (agents.md section 2).
- **Closing the window during the 10 s** (decision): the delete is **done**, not lost. A `pagehide` sends the pending
  `DELETE`s at once with `fetch(..., {keepalive: true})`; the owner asked for the delete, and undo only exists in the
  window that showed the toast. If that request does not arrive (a crash), nothing was changed: the conversation is
  simply still there at the next start. Nothing is ever half deleted (the daemon deletes in one call).
- The 10 s are `UNDO_MS` in `components/sidebar/convo.ts`; the setting `kagent.undo-ms` of the page shortens them (the suites of the other
  behaviours do not wait 10 s; one suite check runs the real ten seconds). Holding the pointer or the focus on the toast holds its timer, and
  so the delete (the toast's own rule, `notices.md` section 2).
- Not built: a trash folder on disk (the undo window is the toast; the plan's 30 day trash is dropped).

### 5.1 Several conversations at once

The list of the sidebar can select several rows and act on them with the actions above. Nothing new is stored or sent: each action is
the single call, once per conversation.

- **Select**: Ctrl or Cmd plus click toggles a row; Shift plus click selects the rows from the anchor (the row last toggled, or the first
  one selected) to the clicked row; a plain click clears the selection and opens the row as before. Keyboard: `Space` toggles the focused row,
  `Shift+ArrowDown` and `Shift+ArrowUp` move the focus and extend the selection from the anchor to it (`ArrowUp` and `ArrowDown` alone move
  the focus as they did). `Escape` clears the selection while the focus is in the sidebar.
- **A range is made from the list, not from the DOM**: it takes the ids in the order the list draws them (`visibleOrder`, built from the
  sections: the folders that are open, "This machine", the dates, the Archived group when it is open, or the search result), so a row that
  is not drawn is still inside the range. Today the sidebar list is not windowed (the windowing of `ui-performance.md` section 4 is the
  transcript's), so the only rows not in the DOM are those of a closed folder, and a closed folder is **not** in a range: what the owner
  cannot see he does not delete. A windowed list would change nothing in the range.
- **The bar**: while at least one row is selected a toolbar (`role="toolbar"`, `aria-label` "Selected conversations") sits above the list:
  "3 selected" (polite live region), **Move** (the menu of the row: the projects and "No project"), **Archive** (**Unarchive** when every
  selected row is archived), **Delete** and **Clear**. A selected row is drawn selected (`aria-pressed` on its button, class `selected`).
  The selection is cleared when the query or the Projects/Recent view changes, and a row that is no longer drawn (deleted, hidden by the undo
  wait, or in a folder that was closed) leaves it.
- **Each row, as a single action does it**: Move skips an archived row and one already in that folder; Archive skips a row with a turn
  running and a row with an approval waiting (the daemon refuses it too, 409); Delete skips the same two, so a running turn or a pending approval is never
  touched without a word. The rows that were done leave the selection, the skipped ones stay in it. One notice sums up: "Archived 3.
  Skipped 2: "A" (running), "B" (waiting for an approval)." (no "Skipped" part when nothing was skipped).
- **Delete with undo for all**: the rows are hidden at once and one toast says "Deleted 3 conversations." with one **Undo** that shows all of them
  again (and the open one, if it was among them); when the toast ends the page calls `DELETE /api/sessions/:id` for each, as for one (the
  same `pagehide` rule, the same 10 s, `kagent.undo-ms`). A refusal of the daemon for one brings that row back with its reason and
  does not stop the others. If the open conversation is among them, the newest conversation that is not deleted opens.
- **Drag**: dragging a selected row (with two or more selected) onto a project heading or "This machine" moves the whole selection, with the
  skips of Move; dragging a row that is not selected moves only that row and leaves the selection as it is.

## 6. API (also in `api.md` section 8)

| Route | Body | Answer |
|---|---|---|
| `PUT /api/sessions/:id/title` | `{title: string}` | `SessionMeta`; 400 for an empty title or over 120 characters, 404, 409 for a subagent's session |
| `PUT /api/sessions/:id/archive` | `{archived: boolean}` | `SessionMeta` (`archived`); 404, 409 for a subagent's session or a running conversation (archiving only) |
| `DELETE /api/sessions/:id` | | 204; 404; 409 `conflict` while a turn runs (it was 204 and a cancel before) |

`GET /api/sessions` lists archived sessions too, with `archived: true`; the window groups them.

## 7. The daemon's page rules

`/settings/models`, `/tickets/KA-1` and any other path that is not a file answer 200 with `index.html` and
`Cache-Control: no-cache` (`server.rs`, `page_cache_control`); a path under `/api/` that matches no route answers 404
`{"error": {"code": "not_found", ...}}` (the API router has its own fallback), never the page.

## 8. What breaks where

First run of `scripts/shell-matrix.py` (before any product change), dark and light, 28 cells per theme and size:
**276 findings**: 1920x1080 74, 1200x820 74, 700x500 124, 340x460 (the widget) 4. By kind: `native-select` 102,
`main-width` 112, `wide-child` 30, `cut-off` 26, `nested-scroll` 6, `h-overflow` 0. The table is ordered by findings
(both themes counted): this is the order H3 fixes the pages in; the shared causes come first because they clear most rows.

| # | Page | Findings | What and where |
|---|---|---|---|
| 1 | voice | 42 | `cut-off` 700x500; `main-width` 1920x1080; `native-select` 1920x1080, 1200x820, 700x500; `wide-child` 1920x1080, 1200x820, 700x500 |
| 2 | settings-general | 20 | `main-width` 1920x1080, 1200x820, 700x500; `native-select` 1920x1080, 1200x820, 700x500 |
| 3 | chat | 18 | `nested-scroll` 1920x1080, 1200x820, 700x500; `wide-child` 1920x1080, 1200x820, 700x500 |
| 4 | settings-models | 16 | `main-width` 1200x820, 700x500; `native-select` 700x500; `wide-child` 1200x820 |
| 5 | tasks | 14 | `main-width` 1920x1080; `native-select` 1920x1080, 1200x820, 700x500 |
| 6 | settings-voice | 14 | `main-width` 1920x1080, 1200x820, 700x500; `native-select` 1920x1080, 1200x820, 700x500 |
| 7 | settings-desktop | 14 | `main-width` 1920x1080, 1200x820, 700x500; `native-select` 1920x1080, 1200x820, 700x500 |
| 8 | settings-tasks | 14 | `main-width` 1920x1080, 1200x820, 700x500; `native-select` 1920x1080, 1200x820, 700x500 |
| 9 | settings-skills | 12 | `main-width` 1200x820, 700x500; `native-select` 1920x1080, 1200x820, 700x500 |
| 10 | settings-memory | 12 | `main-width` 1920x1080, 1200x820, 700x500; `native-select` 1920x1080, 1200x820, 700x500 |
| 11 | tickets | 8 | `main-width` 1920x1080; `native-select` 1920x1080, 1200x820, 700x500 |
| 12 | settings-appearance | 8 | `main-width` 1920x1080, 1200x820, 700x500; `native-select` 700x500 |
| 13 | settings-local-models | 8 | `main-width` 1920x1080, 1200x820, 700x500; `native-select` 700x500 |
| 14 | settings-browser | 8 | `main-width` 1920x1080, 1200x820, 700x500; `native-select` 700x500 |
| 15 | settings-watchers | 8 | `main-width` 1920x1080, 1200x820, 700x500; `native-select` 700x500 |
| 16 | settings-web | 8 | `main-width` 1920x1080, 1200x820, 700x500; `native-select` 700x500 |
| 17 | settings-tools | 8 | `main-width` 1920x1080, 1200x820, 700x500; `native-select` 700x500 |
| 18 | settings-agents | 8 | `main-width` 1920x1080, 1200x820, 700x500; `native-select` 700x500 |
| 19 | settings-calendar | 8 | `main-width` 1920x1080, 1200x820, 700x500; `native-select` 700x500 |
| 20 | settings-telegram | 8 | `main-width` 1920x1080, 1200x820, 700x500; `native-select` 700x500 |
| 21 | settings-hooks | 6 | `main-width` 1200x820, 700x500; `native-select` 700x500 |
| 22 | runs | 2 | `main-width` 1920x1080 |
| 23 | alerts | 2 | `main-width` 1920x1080 |
| 24 | changes | 2 | `main-width` 1920x1080 |
| 25 | security | 2 | `main-width` 1920x1080 |
| 26 | system | 2 | `main-width` 1920x1080 |
| 27 | widget | 2 | `native-select` 340x460 |
| 28 | widget-sheet | 2 | `native-select` 340x460 |

**After H3** (`scripts/test-shell-web.py`, and `shell-matrix.py --out after`): **0 findings** in the 160 cells, at 1920x1080, 1200x820, 700x500
and 340x460, dark and light (before: 276; 1920: 74 to 0, 1200: 74 to 0, 700: 124 to 0, 340: 4 to 0). The run is a test: any finding fails it.
The screenshots of the second run are in `/tmp/kagent-v003-shell-shots/after/`.

Causes, in the order they were fixed:

1. **`main-width` on every settings page** (112): the page header (`.ui-section-head-inner`, a flex row with `margin: 0 auto`)
   shrinks to its content, so the title sits at a different left edge than the cards under it (General at 1920: title at
   985 px, cards at 760 px), and at 1920 the 900 px column is not what the rows below use. Views without a frame (Alerts,
   Changes, Runs, Security, System, Tasks) lay their content out from the left edge: 340 to 460 px of a 1680 px area, or a
   column that is not centered (Changes: 320 px left, 663 px right; Runs: 10 left, 312 right).
2. **`native-select`** (102): 15 selects on General, Voice, Desktop, Memory, Skills, Tasks, Tickets, Voice (view) and the
   settings jump at the top of every page below 900 px; the widget has two (its model and its voice).
3. **Voice view** (42): the live transcript lets a long unbroken word spill out of its box at every size, and at 700 px the
   `.voice-stage` is 2006 px wide and clipped by `main`.
4. **Chat** (18): a user message with a long unbroken string spills out of its bubble (2071 px of text in a 638 px box); the
   code block of a reply is a horizontal scroller inside the scrolling transcript (`nested-scroll`).
5. **Models** (16): at 1200 px the provider detail's section is 765 px in a 740 px box; the two panes do not use the wide cap.
6. **Tickets** (8): at 1920 the content is 1640 px, over the 1600 px cap.
7. The screenshots of each cell are in `/tmp/kagent-v003-shell-shots/before/` and the raw findings in
   `/tmp/kagent-v003-shell-before.json` (not kept in the repo).

### 8.1 At 2560x1440 (added later, with the `stretch` finding)

The six kinds found **nothing** at 2560x1440 (the content columns are capped and centered since H3). The size was then looked at in the
screenshots and one more kind was written for what they showed: `stretch`. First run with it, dark and light, **12 findings**, all in
two pages; after the fixes **0 findings in 212 cells** (26 pages at 2560, 1920, 1200 and 700 px, and the widget with its sheet, in two themes).

| Page | Findings | What and where | Fix |
|---|---|---|---|
| tickets | 10 | the filter field 1309 px and the four "Add to ..." fields 1560 px wide (`.tk-filters input`, `.tk-quick input`) | at most 640 px |
| changes | 2 | the page description (`.page-head .hint`) 1600 px wide on one line | at most `100ch`, for every page header (`shell.css`) |

Not findings, and left as they are: the chat column (the transcript is 1267 px with the assistant's bubble at 640 px and the owner's right
aligned), the Runs and Voice panes (capped at 1600 px and centered by their padding), the settings column (839 px at 2560, centered).

The widget cell is the widget itself (`Overlay.tsx`) plus its sessions sheet; the pages are measured in the full layout (the
drawer sidebar below 900 px). Data is the mock of `picker_web_lib.py` with a few conversations, tickets, runs and changes
(`shell_matrix_lib.py data()`), so a page that needs the daemon's own data (Security, System) is measured with the
daemon stand-in's empty answers.

## 9. Tests

- Rust: the title and archive calls (refusals, events, old metas), the 409 of a running delete, the page and the
  `/api` 404 over a real listener.
- `scripts/test-shell-web.py`, dark and light: each address opens its place, reload and a pasted address, the old
  `#view` links, the token never in the address or in `history`, Back and Forward by button, by `Alt+Arrow` and by
  mouse buttons 3 and 4, an open dialog closes first, scroll is restored; the matrix reports zero findings; rename,
  move (menu and drag), archive (group, search filter), delete and undo, delete after 10 s, delete on `pagehide`.
- The other web suites are run as before; the places where the router or the layout rules changed what they test are
  listed in `IMPLEMENTATION.md` section E.
- Section 10: listed in 10.6.

## 10. The windows (M1, 2026-11-30; plan `plans/main-window.md`, local)

Owner's words: "our main window is breaking all the time and flickering when dragging around"; decided: "use same as
copilot" (the Copilot desktop app has the system frame, `"decorations": true`).

KAgent's window is ONE browser `--app` window of a Chromium-family browser (class `kagent-app`, profile
`<data>/app-profile`, `?app` in the address), started by the daemon (`appwin.rs`), in one of three modes: **full** (the
main window), **compact** (the widget, 340x460, above every window) and **hidden** (in the tray). The page draws the full
layout or the widget layout; the mode switch does not reload the page, so a voice session goes on. **Hidden is closed (R4, section 10.7):** a hidden
window's browser is ended after `footprint.windowCloseAfterSecs` (default 0) and started again, in the same profile and place, when the window is shown.
With `footprint.windowHost` set to `tauri` (off by default) the window is KAgent's own Tauri host instead of the browser: section 10.11.

### 10.1 What there was, and why it flickered

- Frameless in every mode (the daemon's KWin script set `w.noBorder = true`; other window managers got the Motif hint
  "no decorations"). The page drew a 36 px title bar with the window buttons (Shrink to widget, Hide to tray, Maximize),
  a corner grip and eight invisible resize edges.
- A drag of the title bar posted `/api/ui/frame {drag}`; the daemon then started `xdotool getmouselocation` and
  `xdotool windowmove` (or `windowsize` and `windowmove`) every 14 ms until the page said `stop`: about 100 programs a
  second, uneven, a resize from the top or the left in two requests, outside KWin's synced resize.
- An X SHAPE mask (radius 14) rounded the window in every mode. The browser clears the shape on every move and resize,
  and a guard put it back up to 50 ms later, sometimes for the size before the change: the corners blinked and a strip
  of a growing window was cut off.
- `backdrop-filter` on the title bar (full width) and the composer, recomputed on every resize.

### 10.2 The main window (full mode): the system frame

**Replaced on 2026-12-06 by section 10.9**: the main window has no system frame any more. It is frameless like the widget, and the page draws its own bar
(drag, maximize, close) and resize edges. What follows is kept as the record of M1. The sidebar's controls (the table below) and the stored size and place
still hold. The rows "Maximize, double click to maximize, drag, corner grip, resize edges" and "no daemon-driven move or resize" do not.

- **KWin draws the frame** and does every move, resize, snap, tile and maximize itself. The daemon's KWin script sets
  `w.noBorder = false` in full mode (`true` in compact); on other window managers the Motif hint asks for decorations
  in full mode and for none in compact. The app profile's preference `browser.custom_chrome_frame` is set to `false`
  ("use the system title bar and borders") before the browser starts, so the browser asks for the system frame too.
- **No mask**: the shape guard wants no shape on the full window (a shape left from the widget is cleared once, and
  nothing is written after that). **No daemon-driven move or resize**: `/api/ui/frame` answers
  `{ok: false, error: "the main window is moved and resized by the window manager"}` in full and hidden mode, and the
  page sends nothing of the kind there.
- **The page has no title bar.** The `<header>` row is gone from the full layout, with the drag area, the double click
  to maximize, the window buttons, the corner grip, the resize edges and the 14 px rounded clip. The window title is the
  page's `<title>`, "KAgent", in the system title bar. Its controls moved to the top of the sidebar:

  | Control (header until 2026-11-30) | Now |
  |---|---|
  | Sidebar toggle (`#sidebar-toggle`) | first control of the sidebar's top bar (`.sb-bar`) |
  | Back, Forward (`#nav-back`, `#nav-forward`) | the sidebar's top bar, after the toggle |
  | "KAgent" (the logo) | the system title bar (the page's title) |
  | Stop all (only while something runs) | the logo's line, or the top bar where there is none (below, 2026-12-29); it was first in the status row until then |
  | Screen watch chip, time tracker chip, voice chip | the sidebar's status row, in that order, the same chips and menus |
  | Shrink to widget (app window only) | the window buttons at the top right (`.winbtns`, section 10.13); it was the sidebar's `.sb-win` until 2026-12-18 |
  | Hide to tray (app window only) | no sidebar button any more: Close window makes the same call (`ui-settings.md` section 22); the tray menu keeps its own "Hide to tray" |
  | Close window (app window only) | the window buttons at the top right (`.winbtns`, section 10.13) |
  | Maximize, double click to maximize, drag, corner grip, resize edges | the system frame (KWin) |

- **The sidebar is always there**: expanded (240 px) or the rail (48 px) from 900 px of width as before; below 900 px it
  is the rail (it was nothing), and the toggle opens the drawer over the content beside the rail (`left: 48px`). In
  the rail the top bar and the status row are a column of icon buttons, each with an `aria-label` and a `title`: the
  chips show their icon alone, the voice chip is three icon buttons (voice view, mute, end), Stop all is the `stop`
  icon. The keyboard order is what is seen: the top bar (toggle, Back, Forward when enabled), the status row, Stop all
  on the logo's line, then New session and the rest of the sidebar, then the view.
- **Stop all** (2026-12-29, the owner: "we get Stop all button that moves whole menu down... fix it so it will be in
  same line as logo, and make a border around it"). Shown only while something runs; one click posts `/api/stop-all`
  with `{}`; title "Kill switch: cancel every running turn and tool"; accessible name "Stop all" in every form; exactly
  one in the page. A border of 1 px in the danger colour, the small radius, 28 px high, with a hover and a focus ring.
  Nothing above or below it moves when it appears or goes: every line that holds it keeps its height.
  - **With the logo** (the si skin): at the right end of the logo's line. The logo stays centred while there is room;
    with less room it moves left, and then the wordmark is cut, never the button.
  - **A side menu under 280 px** (240 px is the narrowest and the usual width): the `stop` icon alone, same border.
  - **Without the logo** (Settings, the KAgent skin): at the right end of the top bar (`.sb-bar`); it then comes right
    after Forward in the keyboard order.
  - **The rail** (48 px): the icon button stands where the mark stands, at the same height. In the KAgent skin, whose
    rail has no mark, it stands at the foot of the rail's free space, above the views.
  - **The drawer** has none: the rail beside it keeps the only one (the scrim does not cover the rail).
- **Size and place**: while full, the window manager owns them. When the window leaves full mode (to the widget or the
  tray) the daemon reads its frame geometry (the client geometry widened by `_NET_FRAME_EXTENTS`) and stores it in
  `<data>/window.json` (`full`); when it comes back to full mode it is put there again (a sane size only: at least
  560x400), else centred at 1200x820 as before. The widget's place is stored as before (`compact`). The mode is stored
  too (`mode`), so a daemon restart adopts the window in its real mode instead of guessing from its width.

### 10.3 The widget (compact mode): frameless, square while it moves

- Frameless and rounded (radius 14) as before; it is small and stays above every window.
- **The drag is in the daemon's own process**: pointer down on the widget's top posts `/api/ui/frame {drag: "move"}`
  (or `"resize:<edge>"` from one of its edges). The daemon opens one X connection for the drag, selects XInput 2 raw
  motion and raw button release on the root window (they arrive while the browser holds the pointer), and on each
  wake-up drains every pending event, asks for the pointer once (`QueryPointer`) and sends ONE `ConfigureWindow` with
  the new position (and size, in the same request, for a resize from any edge). Moves are coalesced: many events, one
  request. No program is started and no fixed sleep runs per step. The drag ends when the button is no longer down
  (read from the pointer, so a lost pointer-up in the page cannot leave it running), on the page's `stop`, or when the
  window is gone; a `stop` wakes the drag at once (a client message to the drag's own window).
- **The mask guard is paused** from the drag's start to its end (the window is square while it moves: the browser
  clears the shape, and nobody puts it back); at the end the rounded shape is put ONCE, for the final geometry. The
  guard's decision is pure: `wanted(mode, maximized, dragging)` is "hands off" while dragging, radius 14 in compact,
  no shape otherwise. (Since section 10.10 the main window has the same radius while it is not maximized.)
- A failed request clears the cached window id. Wayland and desktops without XInput 2: the drag does nothing and says
  so once in the log (the widget stays where it is). `/api/ui/frame` answers before the drag opens its connection, so it
  says `{ok: true}` there too.

### 10.4 The ticket: the token is on no command line

The window was started with `--app=http://127.0.0.1:7878/?app#token=<token>`: the long-lived API token was in the
browser's command line, readable by every process of the owner through `ps` (and by `systemd-run`'s unit until its
description was fixed). Same for `xdg-open` in the KRunner "Open", the menu entry of `desktop-integrate.sh`, and the
`curl` and browser lines of `kagent-overlay.sh`.

- **A ticket**: 64 hex characters from the system's randomness, made by the daemon, good for **30 seconds** and **one
  use**, kept in memory only (at most 8 at a time; a ninth drops the oldest). `appwin/ticket.rs`.
- **Who makes one**: the daemon itself when it starts its window (`#ticket=<id>` in the address of the browser it
  starts); a launcher outside the daemon asks `POST /api/ui/ticket` (bearer, like every `/api` route) and answers
  `{ticket, expiresInSecs: 30}`. A shell launcher sends the bearer header on standard input (`curl -H @-`), never as an
  argument, and reads the token file with `cat` of its path.
- **The exchange**: the page removes the fragment with `replaceState` first, then posts `POST /api/ticket/redeem
  {ticket}` (no bearer: the ticket is the credential). Accepted only from a loopback peer (`ConnectInfo`), with the Host
  check of every route, and with no `Origin` or the daemon's own (`http://127.0.0.1:<port>`, `http://localhost:<port>`).
  The answer is `{token}` once; the token goes to `localStorage` as before. A used, expired, unknown or malformed
  ticket answers 401 `{"error": {"code": "ticket_refused", "message": "This window's ticket is used or expired. Open
  KAgent again from the tray."}}`. A ticket that matches is used up by that one request; a wrong one does not use up
  the right one. Another peer or origin answers 403 and uses nothing up.
- **The page**: a refused ticket shows that sentence in the gate. A `#token=` fragment is refused: it is removed from the
  address and not stored, and the gate says "This address carries KAgent's API token, which is no longer accepted
  there: other programs could read it. Open KAgent from the tray." No old launch line is kept working: every launcher
  KAgent ships uses a ticket, and the widget is the daemon's own window. (The Plasma widget in `plasmoid/` still opens
  `/#token=`; its Open button shows that sentence until it is moved to a ticket: `docs/TODO.md`.)
- **The sockets**: `/ws` and `/live` open with a ticket of their own (`POST /api/socket-ticket`, `token-guard.md`
  section 4.2), so the token is in no address the page opens either.
- **Never logged**: neither a ticket nor the token is written to a log line, an error, a scope description or an
  address that stays in the history; the daemon logs "window ticket accepted" or "refused" without the value.
- `kagentd`'s start line no longer prints the token: "open KAgent from the tray, or run `scripts/kagent-open.sh`".
- Launchers: `scripts/kagent-open.sh` (new: asks the daemon to show its window, `POST /api/ui/window {mode: "full"}`,
  the header on standard input), the menu entry "KAgent" of `desktop-integrate.sh` runs it (the entry is rewritten in
  place, so running the script again updates an older installation), `kagent-overlay.sh` opens its window with a
  ticket, KRunner's "Open" shows the daemon's window (and the conversation) instead of opening the default browser.

### 10.7 Hidden is closed, one profile, flags (R4; `footprint.md` section 8)

- **Hidden** (the tray, "Hide to tray", `{mode: "hidden"}`) used to be a minimized browser with all its processes. Now the daemon
  counts from the hide and, when `footprint.windowCloseAfterSecs` (default 0: at once) has passed and no voice session lives in the page, asks
  the window manager to close the window and ends the browser (it never closes a window while it is shown, and `footprint.windowKeepWarm`
  keeps the old behaviour). The mode stays `hidden`; "show", the tray's toggle, KRunner and "Listen" start a new browser with a new one-time ticket
  (section 10.4), in the mode and place of `window.json`, and the address carries `?resume` so the page opens at the place the last window was closed at.
- **One profile** for the main window and the widget, `<data>/app-profile`; an older `<data>/widget-profile` is retired once
  (`footprint.md` section 8.3). The reader's browser keeps `<data>/reader-profile`; neither is the owner's browser profile.
- **The command line** gains the six memory flags of the plan (`footprint.md` section 8.4) and nothing else; it still carries no token and no ticket
  beyond the one-time `#ticket=` fragment.
- **A pending approval** is not answered by the closing; the owner is told on the desktop (`footprint.md` section 8.6).
- The corner guard (`rounded.rs`) does nothing while there is no widget: it wakes when the daemon starts, adopts or changes the window, scans for
  the widget with a backoff that ends, and compares the shape once a second only while the widget exists (it asked the X server about 100 times a second with no window before).

### 10.8 The window appears in its mode, and only when ready (W1, W2; plan `plans/window-shell.md` section 3.3, local)

Causes (plan section 3): the browser maps its window WITH the system frame and the daemon puts it in its mode 0.3 s or more later (B); the
daemon gives up looking after 6 s and nothing runs again (C); a show during the close of the old browser is applied to the dying window (D);
the page paints white first and the layout and the window change in two unsynchronised steps (G, H). KDE only; other window managers keep
`wmctrl` and the Motif hint as before.

**W1: a script that waits for the window.**
- Before the browser is spawned the daemon loads a KWin script (`appwin/watch.rs`, `kwin_watch_script(mode, place, hold)`, a pure function)
  that connects `workspace.windowAdded` and, for every window that is KAgent's, applies the mode's properties and the place at once; it also
  goes through the windows that already exist. A window is KAgent's only when its `resourceClass` is the daemon's class (`kagent-app`) AND its
  `windowRole` is `pop-up` (the app window); a normal tabbed Brave window of the same profile (a `target=_blank` link, a crash restore) has role
  `browser` and is never touched.
- The mode's properties are those of `kwin_mode_script` (compact: `noBorder = true`, `keepAbove`, `onAllDesktops`, `skipTaskbar`, `skipPager`;
  full: the frame on), and the place is `frameGeometry` as there.
- The script text is built from fixed text, the class (from `instance.rs`, a string made into a JSON literal) and numbers and enum values of the
  daemon; never from a title, an address or any string a page or a model controls.
- The daemon unloads the script once the window exists and has been put in its mode (the script acts inside the `windowAdded` call; the
  daemon waits 300 ms after it sees the window), or after 30 s when no window appears. A launch that ends without a window logs one line
  ("window: the browser started but no window appeared in 6 s"; the script stays loaded until its 30 s end, so a late window is still put in its mode).
- If the script cannot be loaded (no `qdbus6` and no `qdbus`), the launch goes on as before (the mode is applied after the window is found).

**W2: shown when ready, one step per switch.**
- `web/index.html` paints the stored theme's background before any script: an inline `<style>` with `html { background: #0b1020 }` (the page's dark `--night`) and, in a
  small inline script that reads `localStorage` `kagent.theme` ("dark", "light", else the system's `prefers-color-scheme`), sets
  `document.documentElement.style.background` to `#eef2fa` (the light `--night`) when the theme in use is light. The Content Security Policy already allows inline style and script; it is not changed.
- The watch script also sets `w.opacity = 0` (when `hold`), so the window is mapped invisible. The page posts `POST /api/ui/ready` after its
  first real paint (after the ticket and the layout; two animation frames) and again after every `layout` command; the daemon then runs
  a one-line script that sets `opacity = 1` on KAgent's window. A 3 s timeout, counted from the moment the window is seen, shows it anyway.
- (Replaced by section 10.9: a switch no longer hides the window.) A mode switch (page button, tray, hotkey) is: opacity 0, the window change, the `layout` command to the page, the page's `ready`, opacity 1.
  The page does not switch its own layout when it is the daemon's window: it asks the daemon and takes the `layout` command (so layout and window
  change together). Hidden is not held. Without KDE nothing is held and nothing waits.
- The state machine is pure (`appwin/ready.rs`, `Gate`): idle; held, with a deadline that starts when the window is seen; the page's ready releases
  it; the deadline releases it; an injected clock in tests.
- `POST /api/ui/ready`: bearer like every `/api` route, no body. It only releases the hold of the window's visibility; it changes nothing else and
  answers `{ok: true}` whether or not a window is held.
- **The close race (D):** `set_mode_with` first waits for a running `close_browser` to end (at most 20 s), then looks whether the window runs.

**KWin API facts (KDE KWin 6 scripting API page, develop.kde.org/docs/plasma/kwin/api, read 2026-12-06).** Confirmed on the page: `noBorder`,
`keepAbove`, `onAllDesktops`, `skipTaskbar`, `skipPager`, `minimized`, `frameGeometry`, `opacity` (read-write; no description given), `resourceClass`
and `windowRole` (read-only; no description), the `workspace.windowAdded(window)` signal. NOT on the page: `workspace.windowList()` (the daemon's
scripts have used it since M1 and it works on the owner's KWin; the new script uses it only for windows that already exist), what values `windowRole`
has for a Brave app window (`pop-up` is from the plan's reading of the window's `WM_WINDOW_ROLE`, not verified here), that `windowRole` is set when
`windowAdded` fires (an X11 role is set before the map), and that `opacity = 0` also hides the window from input and from the taskbar thumbnail.
None of this was run on a real KWin.

### 10.9 No system frame in any mode, maximize from the page, a switch without a flash (W3, 2026-12-06)

Owner's words, about the window of commit `a3b662f`: "when i click on it native top bar on top of window appears, also when expanding it flickers, no
smooth transition from widget to full window, and i cant maximize screen but resize is smooth, but after resize top bar apears again". He decided the look:
the main window frameless too, like ZCode (no system title bar in any mode, the page draws its own bar). The Tauri host comes later; this is the Brave window.

**Causes (measured on a test window of a throwaway daemon, class `kagent-app-test-<pid>`, KDE Plasma 6 on X11):**
- **The title bar comes back (symptoms 1 and 4).** KWin on X11 checks the border again whenever a shaped window loses its shape: a window with no
  shape and a Motif hint that asks for decorations gets KWin's border, whatever a script set with `noBorder` before. Brave asks for decorations (the
  profile's `custom_chrome_frame = false`, Motif `2, 0, 1, 0, 0`, never changed during the test), and Brave clears the window's X shape by itself on its own
  state changes (focus, move, resize). The widget's rounded corners are an X shape (`rounded.rs`). So every click that changes the focus, every drag and every
  resize can remove the shape, and KWin puts the border back. The corner guard then puts the shape back and KWin takes the border away again. Measured: after
  a minimize and a re-activate of the test widget, `_NET_FRAME_EXTENTS` went `0,0,0,0` -> `0,0,28,0` and back about ten times, and stayed at `0,0,28,0`
  after the second re-activate. The one-shot scripts ran once and were unloaded, so nothing undid it.
- **The main window had the frame by design** (section 10.2). The guard also clears the shape in full mode, which by itself brings the border back.
- **Maximize (symptom 3).** The window manager can maximize the window: an EWMH maximize request to the test window gave `_NET_WM_STATE_MAXIMIZED_VERT,
  _HORZ` and 2560x1368, `_NET_WM_ALLOWED_ACTIONS` has both maximize actions and `WM_NORMAL_HINTS` has no maximum size. What was missing is a maximize in the
  page: the page had no maximize control and no double click (section 10.2 left them to the title bar, which was not reliably there).
- **The flicker on expand (symptom 2).** A switch made the window invisible (a one-shot script, its 0.3 s wait), changed it (a second script and wait),
  sent the layout, waited for the page's `ready` and made it visible (a third script): about a second with no window, then the window was back at another
  size. In full mode the border was also added during the switch, and the page's layout changed by 28 px.

**The fix.**
- **The window says it wants no decorations, in every mode.** When the daemon has put its window into a mode (a launch, a switch, a daemon restart that
  adopts the window) it writes the window's `_MOTIF_WM_HINTS` to `2, 0, 0, 0, 0` (flags: decorations; decorations: none) with one X request in its own
  process (`appwin/frameless.rs`; no program is started). KWin reads this hint every time it checks the border, so a lost shape no longer brings the border
  back. On other window managers this is the hint they honour (it replaces the old "decorations in full mode" hint). The profile keeps
  `custom_chrome_frame = false`: with `true` Brave draws a title bar of its own in an app window.
- **A script keeps the border off for the life of the window (KDE).** The KWin script that waits for the window (section 10.8) is no longer unloaded
  when the window appears. For each KAgent window (class and role `pop-up`, as before) it connects the window's `activeChanged`, `frameGeometryChanged`,
  `clientGeometryChanged` and `maximizedChanged` signals and sets `noBorder = true` whenever it finds it false. It does not connect `decorationChanged`:
  setting the border while KWin is still making the decoration would call KWin's decoration code from inside itself. Adding a border always changes the frame
  or the client geometry, and that signal comes after KWin is done. The daemon keeps the script's handle and unloads it when the window's browser is
  closed. A daemon restart that adopts an open window loads one again. A daemon that dies leaves its script in KWin until the session ends. The script only
  keeps windows of that class frameless, and the next launch adds a script of its own, which does the same.
- **The mode's properties.** Full mode: `noBorder = true`, `keepAbove`, `onAllDesktops`, `skipTaskbar` and `skipPager` false. Compact as before. The
  script text is still made only of fixed text, the class as a JSON string, and the daemon's numbers and enum values.

**The main window's bar (the page).**
- The `.winbar` strip at the top of the view (main window, `?app` only) is the drag area: pointer down on it (not on a button) posts `/api/ui/frame
  {drag: "move"}`, the same in-process drag as the widget's (section 10.3). A double click on it posts `/api/ui/window {maximize: "toggle"}`. It holds two
  buttons, **Maximize** (`aria-label` "Maximize", title "Maximize the window"; when maximized "Restore", "Restore the window") and **Close window** (as before).
- The main layout has the eight invisible resize edges (`ResizeEdges`, the widget's) while it is not maximized. They post `/api/ui/frame {drag:
  "resize:<edge>"}`.
- `/api/ui/frame` now moves and resizes the window in compact AND full mode. It answers `{ok: false, error: "the window is maximized; restore it first"}` for
  a move or resize of a maximized main window, and `{ok: false, error: "the window is hidden"}` in hidden mode. The main window's smallest size in a resize is
  560x400 (the widget's stays 240x280). At the end of a drag of the main window no shape is put: the main window has none.
- **Maximize:** `POST /api/ui/window {maximize: true | false | "toggle"}` (bearer, like every `/api` route; `mode` and `maximize` are not sent together).
  Only in full mode, otherwise `{ok: false, error: "only the main window is maximized"}`. "toggle" reads the window manager's `_NET_WM_STATE` now (the
  daemon's flag when that cannot be read). On KDE a one-shot KWin script calls `w.setMaximize(on, on)` on KAgent's window. Elsewhere it runs `wmctrl -b
  add|remove,maximized_vert,maximized_horz`. The answer is `{ok: true, maximized: <bool>}` and the page shows Maximize or Restore from it. "toggle" reads
  the real state, so a maximize from the keyboard or the desktop does not make the next one go the wrong way (the page's label may lag until its next call).
- The sidebar has no window buttons (`.sb-win` is gone, section 10.13): Shrink to widget is in the window buttons next to Minimize, Maximize and Close.

**A switch without a flash.**
- A switch of a running window no longer makes it invisible. The daemon runs ONE KWin script that sets the mode's properties and the frame geometry in one
  assignment, and goes on as soon as KWin has run it. The script is unloaded 300 ms later in the background, and the daemon does not wait for that. Then it
  sends the `layout` command, or answers the page's call, which takes the layout when the call is answered (section 10.8).
- Why it cannot flash: the window is never unmapped or made transparent during a switch. The border is the same (none) before and after, so no 28 px bar
  appears and the page's size changes once. The geometry changes in one configure request, not a placement and then a resize. The color under the page is
  the same in both layouts (`web/index.html`). What can remain is one or two frames of the old layout at the new size.
- A launch is still held invisible until the page's first paint (section 10.8): that is a new window, not a switch.

**Not taken, and why.**
- A KWin window rule (`~/.config/kwinrulesrc`, "no titlebar and frame: force") would also keep the border off. It is the owner's configuration and was not
  written. The owner can add one: the Motif hint and the script make it unnecessary.
- `custom_chrome_frame = true`: Brave then draws its own title bar in an app window.

**KWin API facts** (develop.kde.org/docs/plasma/kwin/api, read 2026-12-06): `Window` signals `activeChanged`, `frameGeometryChanged`,
`clientGeometryChanged`, `maximizedChanged`, `decorationChanged`; `noBorder` read-write; `setMaximize(vertically, horizontally)`. There is no
`noBorderChanged` signal, and `QTimer` is not on the page (the script does not use it). How KWin re-checks the border after a lost shape is KWin's X11 code,
not the page: it is the measured behaviour above.

**Tests.** The script text per mode (full: `noBorder = true`; the keeper's four signals; not `decorationChanged`); the script stays loaded after the window
appears and is unloaded on close (a fake KWin); the Motif hint is "no decorations" in every mode; the frame refusal per mode and maximized state; the
maximize body, the toggle and the refusal outside full mode; the maximize script; a switch does not hold the window. Web: the main layout's bar, its
drag, double click, Maximize/Restore and Close, the resize edges in the main layout and not while maximized. On the desktop: one check on a test window of
a throwaway daemon (scenarios S-window).

### 10.10 The main window is rounded like the widget (2026-12-06)

Owner's words: "rounded corners on full window mode that is not full screen", with ZCode beside it as the example.

- `rounded::wanted(mode, maximized, dragging)` answers the radius (14) for the widget AND the main window; no shape while
  the window is maximized or hidden, hands off while it is dragged or resized (square while it moves, round at rest: the
  drag puts the shape once at its end, `drag::limits` gives the main window the same radius).
- The guard thread also wakes on a new size of the window (`ConfigureNotify`), and it reads "maximized" from the window
  manager at that moment: the main window is not polled once a second as the widget is, so what the daemon last heard
  could be old. A maximize clears the shape and a restore rounds the window again.
- The view inside the window is an inset rounded panel in the System Interface skin (`brand.md`), so a maximized window
  still shows round corners inside its frame.
- Not changed: after a daemon restart a window opened from the launcher is found by the scan with its backoff, so it can
  stay square for up to about half a minute (seen on the widget on 2026-12-06).
- Tests: `the_widget_and_the_main_window_are_rounded_unless_maximized`; `drag::limits`; the guard against the real X
  server (`x11_guard_...`, gated by `KAGENT_X11=1`) passes. Seen by the owner on his window.

### 10.11 KAgent's own window on Tauri (T0, T1; plan `plans/window-shell.md` sections 5 and 6, local)

The owner decided on 2026-12-06: frameless like ZCode, the host "same as copilot" (the GitHub Copilot desktop app is Tauri 2 with
WebKitGTK). Until T4 of the plan the Brave window of sections 10.2 to 10.10 stays the default; the Tauri host is used only when the
owner says so.

**Which host.** `footprint.windowHost` (`config.md`, a protected key like the whole section): `browser` (default) or `tauri`. With
`tauri` the daemon looks for the program `kagent-window` next to `kagentd`, else on the `PATH`; when there is none the browser opens
the window and the daemon logs one line ("window: footprint.windowHost is tauri but kagent-window is not installed; the browser opens
the window"). The choice is made at each start of the window, so a change of the setting applies from the next one.

**The host, `kagent-window`** (`window/`, a cargo workspace of its own: the daemon's build never needs the GTK and
WebKitGTK headers). One frameless window (`decorations: false`, `transparent: true`, `shadow: false`), created invisible, no
devtools, its WebKit profile in `<data>/window-profile`. It is a dumb host: the daemon owns the modes, the places and the life of the window.

- **Start.** The daemon starts it in the scope of section 10.7 ("KAgent window") with NO argument but its path. The first line of its
  standard input opens the window:
  `{"cmd": "open", "url": "http://127.0.0.1:<port>/?app[&compact]&resume#ticket=<ticket>", "mode": "compact" | "full", "place"?: {x, y, w, h}, "dataDir": "<data>/window-profile"}`.
  The address is the browser's (section 10.4: the one-time ticket in the fragment, `listen=<marker>` when voice starts with it);
  it is never on a command line, in the environment, in a log line or in an error. A first line that is not `open`, or whose address
  is not `http://127.0.0.1:<port>`, ends the host with an error line that does not quote it.
- **Then, one line each:** `{"cmd": "mode", "mode", "place"?}` (the widget: 340x460 at least 240x280, above every window, on
  every desktop, out of the taskbar; the main window: 1200x820 at least 560x400, none of those; a place moves and sizes it),
  `{"cmd": "show"}`, `{"cmd": "hide"}` (the page and a voice session in it live on), `{"cmd": "quit"}`. A line over 16 KB or not
  one of these is refused with an error line. The end of standard input (the daemon is gone) ends the host: a daemon that
  restarts starts a new host, it does not adopt the old one.
- **Shown when ready.** The window is created invisible. The daemon holds the gate of section 10.8 from the start (its 3 s
  timeout counts from the start, as the host has the window at once) and sends `show` when the page posts `/api/ui/ready` or
  the timeout ends. A mode change of a shown window sends `mode` and `show`; one to hidden sends `hide`.
- **Close.** The window manager's close (Alt+F4) hides the window and the host writes `{"ev": "closeRequested"}`. When the
  lifecycle of section 10.7 closes a hidden window, the daemon sends `quit`, closes the pipe, waits up to 5 s and then ends the
  process as it ends the browser.
- **What the host writes** on standard output, one JSON line each: `opened`, `closeRequested`, `permission` (what was asked and
  whether it was allowed) and `error`; since T3 also `place` (section 10.13). Never an address. The daemon reads them (section 10.13).

**Security (named as such).** Every decision is a pure function of `window/src/policy.rs`, tested:
- The window shows only the daemon's origin `http://127.0.0.1:<port>`, taken from the address of the `open` line. A navigation of
  the window or of a frame to any other origin (another port, `localhost`, `https`, `file:`, `data:`, `javascript:`, a `blob:` of
  another origin) is refused. Allowed besides the origin: `about:blank` (the empty first page) and `about:srcdoc` (the frames of the
  inline widgets, `widgets.md`); a `blob:` address of the daemon's origin is that origin (the page's downloads).
- No second window: `window.open` and `target=_blank` are refused. An `http` or `https` link that is not the daemon's (and has no
  user or password in it) is handed to the system browser with `xdg-open <link>` (the link as one argument).
- Permissions: the microphone (`getUserMedia` with audio and no video) is allowed while the page is on the daemon's origin; every
  other request (camera, screen, location, notifications, device lists, pointer lock, media keys, storage access, anything new) is
  denied. The handler answers every request itself, so WebKit asks nobody else.
- The page gets no Tauri command, except the five of section 10.12 (T2): a capability limited to the main window and to the
  daemon's origin. Every other call of a remote page into Tauri is refused.
- The media settings are fixed: media streams and Web Audio on, audio without a click (Listen from the tray), WebRTC off. WebKit's
  fake microphone is used only by a debug build with `KAGENT_WINDOW_MOCK_CAPTURE` set (the checks without hardware).
- The WebKit profile holds the token in its local storage, as the browser's profile does (`token-guard.md` section 5).

**Not in T1** (the plan's next stages): the page's own bar, drag and resize edges for the Tauri window (T2, section 10.12); the host's geometry
reports into `window.json`, the close to the tray without ending the process, the one-step switch (T3, section 10.13); the Tauri host as the
default and the removal of `app/` (T4, section 10.14: the host is NOT the default yet, the owner switches it on).

**T0, what was measured without the owner's screen** (2026-12-15, a virtual X display with `kwin_x11`, a throwaway daemon, the fake
Gemini Live, WebKit's fake microphone; WebKitGTK 2.52.6, Tauri 2.13.1, wry 0.58.2):

| Item (plan section 6, T0) | Here | What was measured |
|---|---|---|
| 1 look | the owner | no frame (`_NET_FRAME_EXTENTS` not set), Motif "no decorations", a 32-bit visual: transparency is possible; the corners need his eyes and T2 |
| 2 drag, snap | the owner | the page has no drag for this window before T2 |
| 3 flicker on resize | the owner | 20 resizes without a crash on software rendering; the NVIDIA path only on his screen |
| 4 show and hide | pass | show to the page's second frame: median 39 ms, max 49 ms over 20; the page kept its state (no reload) |
| 5 microphone | pass (fake device) | a track, `echoCancellation: true`; camera, screen, location and notifications denied |
| 6 echo | the owner | needs speakers |
| 7 worklet, 16 kHz up, 24 kHz down | pass, with a page bug | the `blob:` worklet runs under the page's CSP, frames reach the fake Gemini, its audio plays. WebKit opened the AudioContext at 44.1 kHz and the page decimates by `round(rate / 16000)`: 14.7 kHz labelled 16 kHz (`web/src/voice/live.ts`; fixed in the page, not here) |
| 8 voice with no click | pass | `listen=<marker>` started the session; both AudioContexts ran without a gesture |
| 9 memory and CPU | the owner | software rendering: 355 MB and 12.8 % of a core with the widget shown (the orb drawing), 340 MB and 0.07 % hidden |
| 10 long conversation | the owner | 400 messages: no frame over one tick of the virtual display's 30 Hz clock while scrolling and typing; the 16 ms line needs a real screen |
| 11 Wayland | see section 10.15 | in a nested virtual `kwin_wayland` the page, the microphone and the locks work; after a hide the next show drew no frame (T0). Measured again on 2026-12-24 with the same packages: hide and show work (section 10.15). The owner's session is X11 |

**Tests.** `window/`: the protocol (every line, a bad line refused without quoting it, the traits of each mode), the policy (the
origin, navigation, new windows, permissions). Daemon: `appwin/tauri_host_tests.rs`: the host is chosen only by the setting and
only when installed; the lines; the command line under systemd; a stand-in host records its command line and environment from
`/proc` and its first input line: the ticket is on standard input only, and neither the ticket nor any 64-hex secret is in the
command line or the environment; the window is held until the page is ready. The browser's tests are unchanged.

### 10.12 The frame the page draws in KAgent's own window (T2; plan `plans/window-shell.md` section 6)

With the browser's window nothing here applies (sections 10.2 to 10.10). With the Tauri host the window has no frame and is transparent
(section 10.11), so the page draws the frame. The look is today's bar (`WinBar`, section 10.9) and the System Interface skin
(`brand.md`), not a new design.

**How the page knows the host.** `window.__TAURI_INTERNALS__.invoke` exists (the host puts it in every page; a browser has none) AND
the address has `?app`. `web/src/host.ts` (`isTauriHost`). `index.html` sets `data-host="tauri"` on `<html>` in its first script, before
the first paint, so there is no opaque frame at start. A tab, the browser's window, or an object with no `invoke`: no host, no change.

**What the page draws.**
- The window buttons (`.winbtns`, section 10.13; in the bar `.winbar` or the side pane's header): **Shrink to widget**, **Minimize** (new, `aria-label` "Minimize", title "Minimize the window"), **Maximize** or
  **Restore** and **Close window**, in that order (Minimize through the host; without it through the daemon, section 10.13). Close is what it is today: "Hide to tray" through the daemon (`POST /api/ui/window
  {mode: "hidden"}`; the window goes away and KAgent runs in the tray). The empty part of the bar drags the window: pointer down calls the
  host's `start_dragging` and the window manager moves it. A native drag swallows the second click of a double click, so the second press
  within 400 ms on the bar is the double click: it calls `toggle_maximize` and starts no second drag. The widget's top (`.widget-top`)
  drags the window the same way; the widget has no bar.
- The eight resize edges (`.rz`, the daemon-drag's own elements): 6 px wide, corners 12 px; a press calls `start_resize_dragging` with
  the direction (North, South, East, West, NorthEast, NorthWest, SouthEast, SouthWest). Not drawn while the window is maximized.
- Corners: `<html>`, `<body>` and `#root` are transparent; `.app` is a 12 px rounded panel (`overflow: hidden`, an opaque ground under the
  skin's glass, a 1 px line of the skin's `--shell-line`). The widget is a 12 px rounded `#root` (not `body`: a `body` background would
  be taken over by the canvas and fill the corners). Maximized: `<html data-maximized>` and the corners are square (radius 0, no line).
  Styles: `web/src/styles/host.css`, all under `:root[data-host="tauri"]`.
- The maximized state: the page calls `toggle_maximize` and then `is_maximized`, and reads `is_maximized` on every `resize` of the page
  (a key or a snap of the window manager may maximize too). The daemon's `maximize` route and `/api/ui/frame` are not used with this host.

**What the page may call (security, named as such).** Five commands of the main window and nothing else: `start_dragging`,
`start_resize_dragging`, `minimize`, `toggle_maximize`, `is_maximized` (Tauri's `plugin:window|<name>`; the permissions
`core:window:allow-start-dragging`, `-start-resize-dragging`, `-minimize`, `-toggle-maximize`, `-is-maximized`).
- The capability is `window/capability/page.json`: `windows: ["main"]`, `remote.urls: ["<origin>/*"]`, those five permissions, no
  default set. It is a template, kept OUT of `window/capabilities/` (which the build loads), so a build alone grants the page nothing.
  The host fills in the daemon's origin `http://127.0.0.1:<port>` from the address of its `open` line and adds the capability at start
  (`app.add_capability`, `window/src/capability.rs`). Tauri can limit a command to the runtime origin this way, so the fallback (the
  action through the daemon to the host's standard input) is not needed and not built. The capability is not widened to a port wildcard.
- `internal_toggle_maximize` (what Tauri's own `data-tauri-drag-region` script calls) is NOT granted: the page does not use that
  attribute; it has its own handlers.
- Tests: `window/` unit tests parse the filled template and assert the exact five permissions, `["main"]`, the exact origin (each
  daemon its own port), no `local` or `webviews` key, and that no capability file is in `capabilities/` nor named in `tauri.conf.json`.
  `scripts/test-window-x11.py` runs the real host and a probe page on the daemon's origin that calls 31 commands (the five and 26 of the
  window, webview, app, path, event, resources, menu, tray and image plugins, and one that does not exist): exactly the five answer.
  `scripts/test-window-web.py` records every call the page makes in a run of the whole frame and asserts it is one of the five.

**Fixes made in the same stage.**
- `<data>/window-profile` (the host's WebKit data; its local storage holds the token) is known to the growth sweep: not in any cache
  trim (WebKit's folder names are not known with certainty, so nothing is trimmed in it, `footprint.md` section 7.2) and not entered by
  the `.tmp` rule; the daemon makes it with mode 0700 and tightens an older one.
- The microphone is sent at 16 kHz whatever the device runs at (`web/src/voice/resample.ts`, `voice.md` section 15).

**Tests.**
- `scripts/test-window-web.py` (headless Chrome, the host faked by `window.__TAURI_INTERNALS__.invoke`, dark and light): the bar and its
  three buttons; the drag, the double click, the eight edges and their directions, with no call to the daemon's frame routes; Maximize
  and Restore, the state read after a resize; the corners read from a screenshot with a transparent background (four corner pixels
  alpha 0, the middle and the edge midpoints opaque; square and opaque when maximized); the widget's top, edges and corners; the page's
  calls are only the five; with no host: the browser window's bar is as before (Maximize, Close, 5 px edges, the daemon's drag, no host
  mark), a tab with such an object draws nothing, an object with no `invoke` is no host.
- `scripts/test-window-x11.py`: the real `kagent-window` on a virtual display (`xvfb-run`, `kwin_x11`, a private D-Bus, temporary XDG
  folders, no sound server, the page served by the web suites' mock) with real mouse events (`xdotool`): the bar drags the window by the
  pointer's way, the south east corner and the west and north edges resize, a double click and the Maximize button maximize
  (`_NET_WM_STATE`, the screen's size) and restore, Minimize minimizes (`_NET_WM_STATE_HIDDEN`), the window has no frame, and the probe.

**Not verified.** The look of the corners on the owner's compositor and GPU (the transparent corners were read from Chrome's screenshot
and seen on a virtual display under `kwin_x11`); the feel of drag, snap and double click on real hardware and across monitors; Wayland
(section 10.11); the flicker on a resize with NVIDIA.

### 10.13 The tray, the mode switch and the places of KAgent's own window (T3; plan `plans/window-shell.md` section 6)

With the browser's window nothing here applies (sections 10.2 to 10.10 stay as they are). `footprint.md` section 8 holds the lifecycle.

**The tray.** The daemon's tray (`tray.rs`, the StatusNotifier icon) is the only tray: the host has none and draws nothing outside its
window. Its Open, widget, main window, Listen and Quit entries, the hotkey and `POST /api/ui/window` all end in `AppWindows::set_mode_with`,
which tells the host; nothing of the tray changes.

**Hide and show.** A hide (the page's Close, the tray's toggle, `{mode: "hidden"}`, or the window manager's close, which the host reports as
`closeRequested` and the daemon takes as a hide) is the host's own `hide`: the window is unmapped, the page and a voice session in it live on
(their timers run slower while the window is not drawn; no audio is stopped). Show maps the same window again: the same page, in the layout,
the open conversation and the unsent composer text it had. When the host has ended meanwhile (below), show starts a new one in the mode and
place of `window.json`, and the page opens where it was (`resume`, section 10.7).
- **The host ends** `footprint.windowCloseAfterSecs` after the hide (default 0: at once), by `quit` and then, after 5 s, by the signal, as
  the browser does. Never while the page is needed (`closing::page_needed`, pure, tested): a voice session lives in it (its status is not
  `idle` or `error`: the microphone and the playback are the page's), or an approval card waits for the owner (`broker.pending()`; the browser's
  window is closed with a card waiting, as before, because it is the daemon's: `card_notice.rs`). The question is asked again every 30 s.
  Whether a voice session needs the page is what the daemon knows itself (an open voice connection) or what the page last reported: the
  page reports every few seconds, so its word alone lost a session that was hidden right after it began (one run in five, 2026-12-16).
- **A host that ended by itself** (killed, a crash): its standard output ends, the daemon drops its pipe, process and gate, takes the mode as
  hidden (`last_visible` stays) and the next show starts a new host. A reader of an older host does nothing (a counter names each host).

**The switch between the widget and the main window** is one visible step. The page's layout changes in the same window (no reload), so
the daemon holds the window until the page painted the new layout:
1. The daemon sends `{"cmd": "mode", "mode", "place"?, "veil": true}` when the mode's layout differs from the page's (`last_visible`), and
   holds the gate of section 10.8 (its 3 s timeout counts from now). A host just started was given its mode and place in its first line and
   gets nothing more; a mode change that keeps the layout (hide and show of the same mode) sends no veil.
2. The host makes the window see-through (GTK opacity 0, and deaf to the pointer: an input shape), maps it if it was hidden, then sets the
   always-on-top, taskbar and desktops traits and the size and place of the mode. The window stays mapped: an unmapped WebKit view runs no
   animation frames (measured: 0 frames in 2 s hidden, 60 shown), so its page could never say it painted.
3. The daemon sends the page its `layout` command (the tray and the route do it, as before), the page switches and posts `/api/ui/ready` after
   two frames, `spawn_show` sees the ready (or the timeout) and sends `show`.
4. `show` maps the window if it is not, makes it opaque again and gives it the focus. The first frame the owner can see is the new layout in
   the new size. A window created by `launch` is held the same way (created see-through and mapped; `show` when ready).
Without a compositor the opacity is not applied and the window is seen at once (the corners could not be transparent either).

**Places.** One place per mode in `window.json` (`compact`, `full`), kept by the daemon, as before; the host's own window-state store is not
used. The host reports `{"ev": "place", "mode", "x", "y", "w", "h", "maximized"}` (physical pixels, the window's own size: it has no frame)
once the window has been still for 300 ms after a move or a resize, never while it is see-through, hidden, or within 700 ms of a mode
change (those moves are the daemon's own). The daemon keeps it when the `mode` is the one it is in, the numbers are in range and sane for
the mode (`sane_compact`, `sane_full`: the stored places of the browser's window are checked by the same functions), and it is not maximized
(a maximized window sets the flag `maximized` and keeps the size from before). A place on a monitor that is gone and a size larger than the
screen come back visible: `places::fit` in the host, with the monitors it sees (the primary first), puts a place that is not seen (less than
100 by 48 px on any monitor) in the middle of the primary monitor, cuts a size to its monitor and moves the window in, leaves a place that is
seen. With no stored place the widget starts at the bottom right of the primary monitor's work area and the main window in its middle.

**What the daemon reads from the host** (`appwin/host_events.rs`; the host is a program of its own, its lines are input like any other):
- A line is read up to 4096 bytes; a longer one is dropped to its end and nothing of it is kept (a host that never ends its line cannot grow
  the daemon). At most 20 lines at once and 10 a second are looked at; the rest are dropped.
- An unknown or malformed line, one of an unknown `ev`, and `permission` and `error` are ignored. `opened`, `closeRequested` and `place` act.
  A `place` has `mode` `compact` or `full`, whole numbers (`x` and `y` within 100000 of 0, `w` and `h` from 1 to 16000), no extra checks of
  the host's version.
- No line is logged, quoted in an error or kept: the host never writes an address or a ticket (section 10.11), and a daemon that never
  prints a line cannot print one either. The daemon logs "window: the host ended" and nothing of what it said.

**Tests.**
- `window/`: `places::fit` and `default_place` (a place seen is kept, a monitor gone, a size too large, no monitor known, small screens), the
  `mode` line with `veil`, the `place` line.
- Daemon: `appwin/host_events_tests.rs` (every line, the ranges, the bounded reader including 10 MB without a newline, the rate, a place of
  the other mode dropped, a maximized one not kept, one place per mode), `closing::page_needed`, `tauri_host_tests.rs` (the lines of a
  switch with and without veil, a host just started gets none, the order of the lines: open, show, mode with veil, show, hide, quit; a stand-in
  host that writes junk and a line of 20 KB: the place of its mode is kept; a killed host is let go and a new one starts; the window manager's
  close is a hide in the daemon).
- `scripts/test-window-x11.py` (the real host on a virtual display with `kwin_x11` and its compositor): the switch both ways with the page
  of the real build and a daemon; times; a frame check (below); hide and show; the places; a killed host; a hide during a voice session
  against the fake Gemini of `scripts/test-live.py` keeps the session.
- The frame check: the screen is sampled during a switch as fast as `xwd` allows; a frame whose window has the new size must look like the
  settled new layout of that size (a coarse 16 by 12 grid of mean colours), never like the old layout stretched or cut.

**Not verified.** The feel of the switch on the owner's screen and GPU (the sampling on a virtual display sees about 10 frames a second);
without a compositor; Wayland (section 10.15); several monitors with different scales (places are physical pixels; the sizes of the modes
are logical); the behaviour of WebKit's timers in a window unmapped for long (a voice session was checked for seconds, not hours).
- **Shown only when it has its new size and the page painted that layout** (2026-12-16). Two races let one frame of the widget's size show the
  main window's layout (1 of 235 sampled frames on a virtual display). (1) The page's `ready` says the new LAYOUT is painted, not that the
  window has its new SIZE: the host keeps the window see-through after `show` until the window's own size event reports the size of the
  last `mode` command and GTK painted 3 frames in it and 80 ms passed (the web process repaints a moment after GTK), at most 500 ms after
  `show` (a window manager that refuses the size cannot keep the window invisible). A `mode` command voids a `show` still waiting. The
  `mode` command changes the size only 40 ms after the window went see-through (the compositor needs that to apply the opacity before the
  resize), and asks for the size again (up to four times, until the window has it): the window manager sometimes drops a size that comes in the same
  breath as a new minimum size (measured: a main window left 560 wide for seconds). (2) `POST /api/ui/ready` takes an optional
  `{"layout": "compact" | "full"}`; the page sends the layout its paint shows, and the gate of a switch (`Gate::hold_for`) takes only a ready of
  the layout it waits for, so a late ready of the switch before cannot open it. A ready without a layout (an older page, the browser's
  window, the first paint of a new window) works as before. (3) Two quick calls of `POST /api/ui/window` ran at the same time: the second read
  the layout the window had before the first ended, took it for no change, and resized the window without the veil. A switch (the mode and
  the page's layout command) now holds `AppWindows::switching()`.
  Check: `scripts/window_rapid_lib.py` (called by `test-window-x11.py`) does 48 switches, 36 of them 100 to 200 ms after each other, and
  samples the screen throughout.

### 10.14 Installing KAgent's own window, the switch and the way back (T4; plan `plans/window-shell.md` section 6)

**The Brave window stays the default** (`footprint.windowHost` = `browser`). The owner has not seen the new window on his screen
yet (flicker on his graphics card, three monitors, echo); he switches it on himself, and switches back the same way.

- **Where the program is found.** `kagent-window` next to `kagentd`, else on the `PATH`, else `~/.local/bin/kagent-window` (where
  `scripts/desktop-integrate.sh` links it: a user service often has no `~/.local/bin` on its `PATH`).
- **The choice** in Settings -> Desktop -> Window, card "Window program": "Brave (as today)" and "KAgent's own window". It reads
  `GET /api/ui/window-host` -> `{setting, installed, using, fellBack, build, notKnown}`: `setting` is the key, `installed` whether the
  program is found, `using` what hosts the window now (`browser`, `tauri` or `none` when it is closed), `fellBack` whether the way back
  below is in force, `build` the exact command, `notKnown` what has not been tried on his screen. When the program is not installed
  the card says so and shows `build`, and the choice is still saved (the daemon opens the browser, as section 10.11 says). The key is a
  protected setting of the `settings` tool (the whole `footprint` section is): the agent can read it and never change it.
- **When it applies.** The next time the window opens, or at once with the button "Switch now": `POST /api/ui/window-host/apply`
  puts the way back out of force, closes the window if it is open and opens it again in the mode it had, with the other host. The
  conversation lives in the daemon and the page resumes it; a running voice session in the page ends (the microphone belongs to the page).
- **The way back that always works.** When the host ends twice in a row, each time within 30 seconds of being started (a crash at
  start, a missing library, a window that cannot be made), and not because the daemon asked it to quit, the daemon opens the Brave
  window instead, in the mode that was wanted, says so ONCE in a toast ("KAgent's own window stopped twice at start: the Brave window
  is open instead. Settings -> Desktop -> Window.") and ONE log line, and leaves the setting as it is. While it is in force
  every window opens in Brave. It ends when the daemon restarts, when the owner changes the setting or when he presses "Switch now".
  A host that was started and could not even be executed counts as an end. An end after more than 30 seconds, or one the daemon asked
  for, starts the count again.
- **The desktop entry and the icon.** `scripts/desktop-integrate.sh` installs, when `kagent-window` exists (built in `window/target/release`,
  or on the `PATH`), a link `~/.local/bin/kagent-window`, the entry `~/.local/share/applications/kagent-window.desktop` (it runs
  `scripts/kagent-open.sh`: the daemon opens its window with the host that is set; an entry that started the host itself would have no
  ticket) and the icon `~/.local/share/icons/hicolor/512x512/apps/kagent.png`. No sudo, only the owner's own folders. `--uninstall`
  removes what the script installed (the three menu entries, the icon, the KRunner plugin, the link when it is a link) and nothing else. The icons of the project are `assets/icons/`.
- **The Plasma widget's Open** asks `POST /api/ui/window {"mode": "full"}` with the bearer header: no token in an address any more.
- **`app/` is gone**: the stale Tauri shell that put the token in an address. Its icons moved to `assets/icons/`.
- **Tests.** `appwin/fallback.rs` (the count, pure), `appwin/tauri_host_tests.rs` (a stand-in host that exits at once: the second end opens the browser,
  one toast, one log line, the setting unchanged; a host that lives or is asked to quit does not count), `window_host_api` (the status and the
  button), `scripts/test-launchers.sh` (the installer and `--uninstall` in a temporary `HOME`), `scripts/test-settings-layout-web.py` (the card),
  `crates/kagentd/tests/no_token_address.rs` (no file opens an address with `#token=`).

### 10.15 Hide and show on Wayland (the Tauri host; spike of 2026-12-24, plan `plans/plan-wayland-hide-show.md`, local)

**What failed.** T0 (row 11 of the table in section 10.11): in a nested virtual `kwin_wayland` with `GDK_BACKEND=wayland`, after a hide
the next show gave no animation frame in 15 s. Only plain hide and show were tried then.

**What was measured now** (2026-12-24, `kwin_wayland --virtual` 6.6.7 under a private D-Bus, WebKitGTK 2.52.6, GTK 3.24.52, Tauri 2.13.1,
tao 0.38.0, wry 0.58.2; WebKit drew on the machine's NVIDIA GPU through DMA-BUF, KWin on software GL and, once, on its default GL; the
fake microphone). Four measures, the host's own `hide` (a GTK unmap) and `show` (`show_all`) unchanged:

| Measure | Line | Result |
|---|---|---|
| M0 a hide hides | KWin no longer lists the window within 500 ms | 63 of 63 hides, at most 8 ms |
| M1 a frame after a show | the page's second animation frame within 250 ms of `show`, 20 of 20 cycles 1 s apart, 3 of 3 after a hide of 120 s | 3 spike runs of 20 and the check's run: 20 of 20 each, 16 to 50 ms (medians 24 to 32 ms); after 120 s: 23 to 25 ms; no frame while hidden; KWin got a new buffer 4 to 22 ms after `show` |
| M2 the page's state | a marker, an input's text, a scroll position, no reload, one `opened` line | kept every time |
| M3 the microphone | the track stays `live` and its frames keep coming; a new `getUserMedia` afterwards is granted by the handler | kept every time, also after 120 s |

A hidden window switched to the other mode (the veil, section 10.13) painted while see-through (17 to 38 ms) and drew after its `show`
(18 to 31 ms). The real page from a throwaway daemon (`windowHost` `tauri`, `windowCloseAfterSecs` 300): five hides and shows through
`POST /api/ui/window` kept the one host, and KWin got a new frame 6 to 8 ms after each show.

**The way chosen: none is needed.** The plan's stop rule says that when today's code passes, no candidate (a redraw nudge, a cycle of
the web view, a minimize by the host or by KWin, the renderer variables, XWayland) is tried. The packages were the same in T0
(installed 2026-12-06), so the cause of T0's failure is not known; T0's host was an earlier build (before the veil logic of section 10.13).
Nothing in `window/` changes for Wayland, so nothing changes on X11. How the host knows it is on Wayland does not matter here: it does the
same on both.

**What stays out** (recorded only, no fix here):
- The veil on Wayland: KWin's opacity of the window stays 1.0 while GTK's opacity is 0 (GTK 3 has no way to pass it on); the page keeps
  painting. Whether a switch is seen half done on a real screen is not known (no picture is taken in the nested compositor).
- The widget's traits on Wayland: KWin reports keep-above, all desktops and skip-taskbar all false in the widget's mode. GTK 3 does not
  set them there: the widget is an ordinary window (not above other windows, in the taskbar).
- GNOME and other Wayland compositors: not measured.

**Not verified.** A real Plasma Wayland session: a real panel and taskbar, a real output's frame timing, fractional scaling, KWin on the
NVIDIA GPU as the session runs it, a real microphone, hours of hiding. The owner's checklist is `docs/WINDOW.md` section 4.

**Tests.** `scripts/test-window-wayland.py` (not a gate suite: it needs `kwin_wayland` and takes about four minutes; run before a pull
request that touches `window/`): the measures above with their lines, 20 cycles and one after 120 s, the hidden switch, the veil and the
traits printed as `MEASURED`, the real page from a throwaway daemon. It runs under a private D-Bus with temporary folders and checks
before it starts anything that it cannot reach the owner's session. X11 stays checked by `scripts/test-window-x11.py`.

### 10.16 The window on Plasma 5 (2026-12-29)

Seen on Plasma 5.24 (Ubuntu 22.04, X11): the window's maximize button did nothing, close came only after the grace, and KDE's frame stayed.
Every KWin script of the window is written for KWin 6, and three things differ in KWin 5: there is no `qdbus6`, a loaded script is run at `/<id>` and
not at `/Scripting/Script<id>`, and `workspace.windowList`, `windowAdded`, `activeWindow`, `desktops[n]` and the window's `maximizedChanged` and
`desktops` do not exist.

- `kagent_core::tools::kwin` is the only place that talks to KWin's scripting. It asks the running KWin for its version once (`supportInformation`, with
  the first of `qdbus6`, `qdbus`, `qdbus-qt5` that answers), and for a major version below 6 it uses the other path and `for_kwin5`, which renames those
  names. On KWin 6 every script is sent unchanged. No answer: KWin 6 is taken, and the next call asks again.
- A script that uses another KWin 6 name needs a line in `RENAMED`; the test over every script of the window fails on the known names only.

### 10.5 The look

- `backdrop-filter` is gone from the surfaces that span the window: the `header` rule (it applied to every
  `<header>`, including the settings page head) and the composer. They keep their translucent colour as tokens
  (`--bar-bg`, `--composer-bg`, dark and light); only the blur behind them is gone. The work panel and the toasts keep
  theirs (they are small and over content by design).
- The full window is square-cornered with the system frame; the widget is rounded as before. (Replaced by section 10.10: the
  main window is rounded too.)

### 10.6 Tests

- Rust: the ticket (one use, 30 s with an injected clock, a wrong ticket does not use up the right one, at most 8,
  loopback only, a foreign `Origin` refused, the routes over a real listener, no ticket or token in any captured log
  line); the command lines of the browser, of the scope and of KRunner hold no token; the KWin script per mode
  (`noBorder` false in full, true in compact); the frame preference; the geometry with frame extents; the stored
  mode; the drag state machine with a fake X connection (moves coalesced into one request per wake-up, a resize in one
  request, the end when the button is up or on stop, the shape put once for the final geometry, no program started:
  the footprint's spawn counter); the guard's `wanted` (hands off while dragging, no shape in full mode).
- `scripts/test-launchers.sh`: `desktop-integrate.sh` against a temporary `HOME` with stand-in programs (twice:
  idempotent; an older entry with `#token=` is replaced); `kagent-overlay.sh` and `kagent-open.sh` with stand-in
  `curl` and browser: no argument of any program holds the token.
- Web (`scripts/test-shell-web.py`, `test-sidebar-web.py`): no `<header>` in the full layout, no resize edges, no grip,
  no rounded clip; the controls of the table above in the sidebar (expanded, rail, narrow), the keyboard order; the
  ticket opens the window and leaves no fragment, a used ticket and a `#token=` address show their sentences.
- On the owner's KWin only (`scenarios.md`): drag and resize the main window by its frame across the monitors, snap
  and maximize it; drag and resize the widget (square while it moves, round at rest); the window after a daemon
  restart.

### 10.13 The window buttons: one group at the top right (2026-12-18)

The owner asked for the window buttons in one row with the other icons, at the window's top right corner, like ZCode (`DesktopWindowControls`: the
last item of the header's action row; with its side pane open, the last item of the pane's header). Before, Shrink to widget and Hide to tray stood
at the end of the sidebar's top bar and the real window buttons were a separate strip left of an open side pane.

- **One group** (`WindowButtons`, `.winbtns`, `role="group"`, `aria-label` "Window"), in KAgent's own window only (`?app`, not the widget). Order, left
  to right: **Shrink to widget** (`aria-label` "Shrink to widget", title "Shrink to the small always-on-top widget"), a small separator gap, **Minimize**
  (the Tauri host does it, section 10.12; in the browser's window the daemon does: `POST /api/ui/window {minimize: true}`), **Maximize** or **Restore**, **Close window** (title "Close the window; KAgent keeps running in the tray"). The group is
  always the far right of its row. The strip has 3 px of padding above and 4 px at the right, so the group ends about 9 px from the window's edge (the shell's own inset is 5 px). Buttons are equal 28 x 24 px with 16 px icons and a 2 px gap; hover gives a background to Shrink, Minimize and
  Maximize; Close hovers in `--bad`.
- **Exactly one group in the DOM.** With the side pane open and beside the view (chat view, not the overlay of a window under 900 px) the group is the
  last item of the pane's header (`.side-head`, one tab or the tab bar), so it is at the window's top right corner. Otherwise (no pane, another view,
  Settings, the pane as an overlay) it is in the view's strip `.winbar`. The strip holds only the group; a view may later put its own icons before it.
- **Dragging.** The empty part of the strip, and of the pane's header, drags the window and a double click there maximizes (`startDrag`, `frame.ts`);
  a press on a button never starts a drag. The resize edges are unchanged.
- **The sidebar has none of it**, expanded or rail; the keyboard order is the toggle, Back, Forward, the chips, Stop all (section 10.2), ... then the window buttons come
  last (they stand after the view in the DOM, or in the pane). "Hide to tray" has no button of its own: Close posts `{mode: "hidden"}`, the same call.
- A browser tab and the widget draw no window buttons. Settings takes over the sidebar and the view's strip stays at the top right.
