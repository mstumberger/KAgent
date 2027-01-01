# Spec: diagrams (D1 to D5)

The agent answers with a drawn diagram: it writes typed data, KAgent checks it, lays it out and draws it in the page, in KAgent's own
theme. The idea (typed data, exact refusals, a diagram that says whether it was measured) comes from archify (Apache-2.0); no code is taken.
`widget_show` (`widgets.md`) stays the tool for a gauge, bars or a table; a diagram is for order, connection and time.

| Stage | Content | State |
|---|---|---|
| D1 | the tool, checks, store, route, `sequence`, `waterfall`, the skill `diagram-design` | this document, sections 1 to 8 |
| D2 | `flow` with KAgent's own layered layout, zoom, path highlighting, export | planned |
| D3 | a run's plan as a live graph, a run's workers as a waterfall | planned |
| D4 | `timeline`, where the time of a turn went, what changed | planned |
| D5 | Mermaid fences (`flowchart`, `sequenceDiagram`) read into these types | planned |

A type that is not built is not in the schema, and a call that names it is refused with the types that exist.

## 1. Tool `diagram_show` (group `desktop`, `tools.md` section 22)

MUT, risk low, no approval, side effect workspace: as `widget_show`. Refused in session `mcp` ("diagrams need a chat session") and to outside
agents (`agent_api/allow.rs`).

Every type: `{title, type, evidence, ...}`.

- `title`: 1 to 80 characters, one line.
- `type`: `sequence` or `waterfall`.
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
a field that belongs to the other type. A child span outside its parent's time is drawn as it is and not refused: real traces have them.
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

At most 60 lines, bundled and reserved like `widget-design`: when a diagram says more than a sentence, when to use a widget or a table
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
