# Spec: diagrams (D1 to D5)

The agent answers with a drawn diagram: it writes typed data, KAgent checks it, lays it out and draws it in the page, in KAgent's own
theme. The idea (typed data, exact refusals, a diagram that says whether it was measured) comes from archify (Apache-2.0); no code is taken.
`widget_show` (`widgets.md`) stays the tool for a gauge, bars or a table; a diagram is for order, connection and time.

| Stage | Content | State |
|---|---|---|
| D1 | the tool, checks, store, route, `sequence`, `waterfall`, the skill `diagram-design` | this document, sections 1 to 8 |
| D2 | `flow` with KAgent's own layered layout, zoom, path highlighting, export | built, section 9 |
| D3 | a run's plan as a live graph, a run's workers as a waterfall | planned |
| D4 | `timeline`, where the time of a turn went, what changed | planned |
| D5 | Mermaid fences (`flowchart`, `sequenceDiagram`) read into these types | planned |

A type that is not built is not in the schema, and a call that names it is refused with the types that exist.

## 1. Tool `diagram_show` (group `desktop`, `tools.md` section 22)

MUT, risk low, no approval, side effect workspace: as `widget_show`. Refused in session `mcp` ("diagrams need a chat session") and to outside
agents (`agent_api/allow.rs`).

Every type: `{title, type, evidence, ...}`.

- `title`: 1 to 80 characters, one line.
- `type`: `sequence`, `waterfall` or `flow` (section 9).
- `evidence`: `measured` (the numbers or steps were read on this machine in this conversation), `from_source` (read from code or a document)
  or `illustrative` (an explanation, not a record). Required; there is no default, so the model has to decide.

`sequence`:
- `actors`: 2 to 12 of `{id, label, sub?}`.
- `messages`: 1 to 40 of `{from, to, label, kind?}` in the order they happen. `kind`: `call` (default), `return`, `async`, `fail`. `from` may
  equal `to`.

`waterfall`:
- `unit`: `us`, `ms` or `s`.
- `spans`: 1 to 200 of `{id, name, start, end, parent?, status?}`. `start` and `end` are numbers in `unit` from 0 to 10^12,
  counted from one common zero (a clock time in ms or smaller is refused). `status`: `ok` (default), `error`, `cancelled`, `running`; only a `running` span may leave out `end`.

Text limits, counted in characters: `id` 1 to 40 of `A-Za-z0-9._-`; `label` and `name` 1 to 60; `sub` 1 to 40. Control characters and
bidirectional overrides are refused. The whole input is at most 64 KB. `deny_unknown_fields` everywhere.

The lists may also come as a JSON text holding the list (a local model sometimes sends one, S20); it is parsed once and checked the same.

## 2. Refusals

All problems are named at once, at most 12, each with its place and what would be right, so that one repair is enough:

    not done: the diagram has 2 problems.
    - messages[3].to: "databse" is not an actor; actors: api, database, cache
    - messages[7].label: 74 characters, at most 60
    Next: correct these and call diagram_show again.

Checked besides the limits: an id used twice; a `from`, `to` or `parent` that names nothing; a parent chain that loops; `end` before `start`;
a field that belongs to another type. A child span outside its parent's time is drawn as it is and not refused: real traces have them.
The model's own text in a refusal is cut to 60 characters.

## 3. Answer and marker

    ::diagram{id="<sessionId>/<n>"}
    Put this line on its own line in your answer, exactly as it is, where the diagram belongs.

- The UI draws the marker (`markdownParse.tsx`) under the rules of the widget marker: alone on the line, a plain session id, 1 to 200.
- A diagram that a turn made and no answer of it placed (a local model drops the line, or writes it without its colons) is drawn by the page
  under the turn's last answer, once the turn has ended. A marker inside a code block or inside a sentence does not count as placed.
- Voice and Telegram drop the line, as every directive. The session export writes `[diagram <n>]`.

## 4. Store and route

`<data>/diagrams/<sessionId>/<n>.json`, mode 0600, folders 0700, written atomically; `.count` holds the last number; at most 200 per session,
then the oldest is overwritten. Deleted with the session and its subagents. The store shares its code with the widget store.

`GET /api/diagrams/:session/:id` (bearer token) answers `application/json`, `Cache-Control: no-store`: 400 for an id that is not plain or not a
number from 1 to 200, 404 when there is none (a link is not followed). The stored form is the checked one with its defaults filled in:

    {"version": 1, "title": "...", "type": "sequence", "evidence": "illustrative", "actors": [...], "messages": [...]}

The route has the remote class of the widget route.

## 5. Drawing (`web/src/components/diagram/`)

- React SVG in the page itself, loaded as its own chunk at the first diagram. All text is set as text; nothing of the data reaches a style, a
  class name, a link, an address or `innerHTML`. `kind` and `status` choose from fixed tables. That is why no frame is needed.
- Layout is a pure function from the checked data and the width to positions, tested without a browser.
- The page checks the shape again before it draws and shows "diagram could not be drawn" for anything else. Missing: "diagram no longer
  available". A diagram never breaks the answer around it.
- A frame like the widget's: the title, the evidence as a badge ("measured", "from source", "illustrative"), then the drawing.
- The drawing keeps its natural size, at least 12 px text; what is wider than the column scrolls inside its own box, never the page. At most
  600 px tall in the answer, then it scrolls; "Full size" opens it over the page (Escape closes, focus returns).
- `sequence`: actors across the top (they stay visible while it scrolls), lifelines, messages from top to bottom, a self message as a loop.
  A long label wraps to at most three lines and never covers another label.
- `waterfall`: a row per span, children under their parent by start, indented; the name left, the bar on one linear axis with 1/2/5 ticks (no two read the same), the
  duration beside the bar. A bar is at least 2 px wide. `running` has an open end and "at least". A span with children is outlined, not
  filled. The total is the wall clock from the first start to the last end, never a sum.
- Colour never stands alone: a return is dashed, a failure has a mark, a status is in words in the row's name for a screen reader.
- The SVG has `role="img"`, the title as its name and a text description: the messages as a numbered list, or the spans with their times.
- Both themes, both skins; nothing moves by itself.

## 6. The skill `diagram-design`

At most 60 lines with its front matter, bundled and reserved like `widget-design`: when a diagram says more than a sentence, when to use a widget or a table
instead, which type, how to choose `evidence` honestly, short labels, one example per type. No diagram for an answer of one or two lines.

## 7. Security

- The data is model output and may carry text of a web page or a program: it is data, drawn as text, with fixed limits.
- Hidden is also refused: outside agents and session `mcp` cannot call the tool.
- No network, no external resource, no new address in the page's content policy.

## 8. Tests

- Rust: every limit at its edge; each refusal's text; several problems at once; unknown field and type; a list sent as text; loops in
  parents; the store (mode, count, overwrite, link not followed, gone with the session and its subagents); the route's 400 and 404; the export.
- Web, `scripts/test-diagram-web.py` against a throwaway daemon, dark and light, at 1280 and 700 px: both types draw; labels do not overlap at
  the limits (12 actors, 40 messages, 200 spans); hostile labels (`<img onerror>`, `</svg><script>`, quotes) show as text and run nothing; the page
  never scrolls sideways; Full size opens and closes by keyboard; a missing and a malformed diagram leave the answer readable.
- With a real local model: 10 runs per type, counted valid at the first call and after one repair. The aim is 8 of 10 after one repair; below
  it the shape of the data is made simpler before D2.

## 9. `flow` (D2)

How parts connect, a process, states. The model names boxes and arrows; it never gives a position, a size or a colour.

### 9.1 Data

- `nodes`: 1 to 40 of `{id, label, sub?, kind?, group?}`. `kind`: `step` (default), `start`, `decision`, `service`, `store`, `external`,
  `wait`, `ok`, `fail`. `group`: the name of a frame round the nodes that share it, 1 to 40 characters, at most 8 different ones.
- `edges` (may be left out: none): 0 to 60 of `{from, to, label?, kind?}`. `kind`: `normal` (default), `async`, `back`, `fail`. `back` says that the arrow returns to an
  earlier step. `label`: 1 to 60 characters. Several edges between the same two nodes are allowed; at most one from a node to itself.
- The text limits, `deny_unknown_fields`, lists sent as JSON text and the refusals are those of sections 1 and 2. Refused with their place: an
  id used twice, a `from` or `to` that names nothing (with the known ids), a second loop at one node, a ninth group.
- Stored with its defaults filled in, as the other types.

### 9.2 Layout (`web/src/components/diagram/flow/`)

Our own layered layout, top to bottom, no dependency: a pure function from the checked data to positions, the same answer for the same data.
Steps: separate parts, turned cycles, ranks, layers, order, x positions, lines with right angles in tracks of their own.

These hold for every accepted input, and a checker that knows nothing of the layout tests them:
- no two nodes, labels or groups overlap; no label lies on a node;
- no line runs through a node, its own included, or under another line's label, and no two lines lie on each other;
- every line ends on the border of its two nodes, in its own direction; a group holds its nodes and no other;
- everything is inside the picture, every number is finite.

Crossing lines are allowed and kept few. At the limits (40 nodes, 60 edges, 8 groups) a layout takes less than 100 ms on the owner's PC.

### 9.3 Drawing

- A kind has a shape or a mark beside its colour (a decision has cut corners, a store a double top line, external a dashed border, `ok` a tick,
  `fail` a cross), and its word is in the node's name for a screen reader. An async line is dashed, a failing one has a cross.
- Text as in section 5: set as text, wrapped, at most three lines for a label.
- The text description lists the nodes with their kind and group, then the arrows as "A to B: label".
- The SVG of a flow has `role="group"`, not `img` (section 5): its nodes are buttons, and an image would hide them from a screen reader.
- Arrow heads and marks are plain paths, so no drawing has an id that another on the page could share.

### 9.4 Zoom

- Only `flow` zooms. Buttons Zoom out, Zoom in and Fit, 25% to 300%. It opens at its natural size when that fits the column, otherwise at the
  size that fits, but not below 75%; then the box scrolls. Here text may be smaller than 12 px, because the reader can enlarge it.
- A picture wider than the box opens with the start of the flow (the first node from the top) in the middle.
- Fit shows the whole picture in the box, never larger than its natural size, not below 25%.
- Dragging the background (or a node: a drag is not a click) moves the picture. Ctrl and the wheel zoom at the pointer. Without Ctrl the wheel scrolls the page in an answer,
  and zooms in Full size. The page itself is never zoomed by it.

### 9.5 Lighting up

- Click a node, or focus it and press Enter: it, everything before it and everything after it stay lit, the rest dims.
- Choose a second node: the shortest path along the arrows between the two stays lit, in whichever direction there is one. No path: the line
  below says so and the second node becomes the chosen one.
- Every arrow counts, `back` ones too. A path lights every arrow of its steps. After a path, a click on a third node chooses that node alone.
- The same node again (either end of a path), the background or Escape clears it. In Full size the first Escape clears, the next one closes.
- One line under the drawing says the result in words ("Database: 2 before it, 3 after it"; "Path from API to Cache: 3 steps") and is read out.
- One Tab stop for the drawing; the arrow keys go from node to node.

### 9.6 Export (every type)

- Save as SVG and Save as PNG in the frame's header. The whole drawing at its natural size, in the theme shown, nothing dimmed.
- The SVG stands alone: its styles are written into it from a fixed list, with no script, no link and no outside resource.
- The PNG is drawn at twice the size, less when a side would pass 8192 px. It is made in the page and nothing is sent anywhere.
- The file name comes from the title: letters, digits and hyphens, at most 60 characters, else `diagram`.
- The page's content policy is not loosened for this.

### 9.7 Tests

- Rust: every limit at its edge, each refusal, several at once, the stored form.
- Layout: the eight graphs of the trial, at least 600 random graphs from a fixed seed up to the limits (groups, cycles, loops, double edges,
  longest texts), each checked against the list of 9.2.
- Web: draws in both themes at 1280 and 700 px; hostile texts stay text; zoom, drag, choosing, path and Escape by mouse and by keyboard; the
  saved SVG parses and holds no script, link or outside address; the PNG has the expected size.
- With a real local model: 10 requests, valid at the first call and after one repair. The aim is 8 of 10 after one repair.
