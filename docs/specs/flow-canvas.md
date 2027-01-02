# The Flows section: tabs, the Map and pictures of workflows

Status: parts F1 and F2a of the flow work (owner, 2027-01-02), read-only. Web only: no daemon change, no new route. Editing on the
canvas, saved positions, triggers made by drawing, a palette and graph-shaped flows come later and are not built here.

Code: `web/src/views/flows/` (the view, the tabs, the two pure functions), `web/src/components/canvas/` (the canvas). Read with
`workflows.md` (definitions and schedules), `triggers.md` (event triggers), `diagrams.md` section 9 (the layout and the look) and
`brand.md` (tokens).

## 1. The menu entry and the address

- A main view `flows` ("Flows"), under Runs in the sidebar, with an icon of its own. It is registered like the other views
  (`nav.ts`, `Sidebar.tsx`, `App.tsx`) and addressed like them (`shell.md` section 2):
  With it there are twelve views: in a window 760 px high or lower the view rows of the sidebar are 28 px, so Settings, the
  last one, stays in reach.

  | Address | Place |
  |---|---|
  | `/flows` | the view, on the tab it was left on |
  | `/flows/.map` | the Map |
  | `/flows/<name>` | the tab of the workflow `<name>` (a workflow name never starts with a dot) |

- Entering at `/flows` (a click in the menu) replaces the address with the tab left open (no history entry of its own). A change of
  tab is a place: Back and Forward move between tabs. A link to `/flows/<name>` opens that tab, adding it when it is not open.
- `ui show flows` is NOT part of this: the daemon's list of views (`crates/kagentd/src/ui.rs`) is a daemon change and comes with a later part.

## 2. Tabs

- The first tab is "Map": always there, cannot be closed or moved. Every other tab is one workflow.
- "+" opens a chooser of the workflows of `GET /api/workflows` (shipped first, then own, each with its description, a filter box);
  choosing one opens its tab (or selects it when it is open). Escape and a click outside close the chooser.
- A tab has a close button. Closing the active tab makes its left neighbour active. Tabs after the Map are reordered by dragging.
- A tab whose workflow has a live run shows a running mark (a dot with the words "running" for a screen reader). Live means a run of
  `GET /api/runs` with that workflow whose state is not `done`, `failed` or `stopped`; the list is read again on `runUpdated`.
- Arrow Left and Right move between tabs and select them, as on the Runs page.
- Kept in `localStorage` `kagent.flows.tabs` as `{open: [names], active: name or ""}` (`""`: the Map). Anything else found there is
  ignored. No other data of a workflow is stored.
- A tab whose workflow is no longer there (not in `workflows` and not in `invalid`) closes itself, with a note naming it; when it was
  the active one the Map is shown. A list that could not be read closes nothing.

## 3. The canvas

- Drawn with `@xyflow/react` (MIT), pinned to an exact version: the owner's choice, made for dragging and wiring that the next part
  turns on. It is the first runtime dependency of the web UI besides React, and it is used only by this view.
- The whole view, and with it the library and its stylesheet, is a lazy chunk (`React.lazy`): the first load of the app does not grow
  by it. Diagrams in answers stay on our own renderer.
- Only `@xyflow/react/base.css` is imported. Every colour comes from the tokens, through the library's `--xy-*` variables and our own
  node and edge components; they use the classes of `diagram.css`, so the picture looks like the diagrams of answers, in both skins,
  light and dark. The library's attribution link stays visible.
- `FlowCanvas` (`web/src/components/canvas/`) takes `canvasMode: 'view' | 'edit'`. It is the one place that decides what may be
  changed. In `view` (the only mode used now): nodes cannot be dragged or connected, edges cannot be reconnected or focused, the
  Delete key removes nothing, and there is no button that unlocks it. Selecting, zooming, panning, Fit, the minimap and keyboard
  focus work.
- `nodeTypes` and `edgeTypes` are constants outside the components.
- Positions come from our layered layout (`diagrams.md` section 9.2, `layoutFlow`), not from the library and not from a new
  dependency: a node is placed and sized as the layout says, and an edge follows the layout's line and label box while both its ends
  stand where the layout put them (else it is drawn as a plain step line).
- A node is a button in the accessibility tree: Tab reaches it, Space selects it, Escape clears. Enter selects, and on the Map it
  also opens a workflow's tab.

## 4. A workflow as a picture: `definitionToFlow(definition)`

A pure function from a definition (`workflows.md` section 2, as `GET /api/workflows` gives it) to nodes and edges, or to the reason
it cannot be drawn.

| In the definition | In the picture |
|---|---|
| the start | node "start" (kind `start`) |
| each step, in order | a node (kind `step`): label `<id> (<role>)`; under it the worker (`subagent <profile>` or `coder <profile>`), `model <ref>` when set, and `for each task` (with `, parallel <n>` when `parallel` is set) |
| a step without a worker that runs for each task | `a team member` in place of the worker (the planner assigns it, `workflows.md` section 26) |
| `gate: owner` on a step | a node "You approve the plan" (kind `wait`) after it |
| a step with `do` | that step is the `do` node itself: label "summary", "push" or "pull request", under it `<id> (<role>)` (kind `service`) |
| the end | node "end" (kind `ok`) |
| the order | `normal` edges: start to the first node, each node to the next, the last to end |
| `on_changes` | a `back` edge from that step to `back_to`, labelled `changes, at most <max_rounds> rounds` ("1 round") |

Checks (`checks`), budgets and protected paths are not nodes; the side panel shows a step's fields.

Cannot be drawn (the tab says why, never a blank canvas): no steps; two steps with one id; an `on_changes.back_to` that names no
step; anything that is not the shape above.

## 5. The Map: `mapToFlow(workflows, schedules, triggers)`

A pure function from the workflows, the schedules (`schedule` of each row) and the triggers of `GET /api/triggers`.

| Data | In the picture |
|---|---|
| each workflow | a node (kind `step`): label the name, under it `shipped` or `yours` |
| each schedule | a node (kind `start`): label "Schedule", under it the time in words (`, off` when disabled), a `normal` edge to its workflow |
| a run trigger | an edge from each source workflow it names to the workflow it starts, labelled with the outcomes (`on ok`, `on ok or failed`, `on ok, failed or stopped`; `, off` when disabled); no workflow named: from one node "Any run" (kind `external`) |
| a GitHub trigger | a node (kind `external`): label "GitHub pull request", under it the repositories, an edge to its workflow labelled with the events (`, off` when disabled) |
| a workflow a trigger names that is not there | a node (kind `fail`): label the name, under it `not found` |

Several triggers that go from one workflow back to itself are one edge with their labels joined (the layout holds one loop a node).
A disabled schedule or trigger is drawn muted and its word says `off`.

Double-click on a workflow node, or Enter on it, opens its tab. A workflow that is not there opens nothing.

## 6. The side panel and the links

- In a workflow tab, selecting a step node shows a read-only panel with the step's fields (every field that is set, as text). Start,
  end and gate nodes show one line saying what they are. No selection: the workflow's description.
- The panel has "Edit in Settings": `/settings/workflows/<name>`, where that workflow is selected.
- Settings -> Workflows has, for each workflow, "Open in Flows".

## 7. States

| State | What shows |
|---|---|
| loading | "Loading the workflows." |
| the daemon cannot be reached, or the list is refused | the reason and a "Try again" button; no canvas, no tab closed |
| the triggers cannot be read | the Map without them, and a line saying why |
| no own workflows | the Map shows the shipped ones and a line: "You have no workflows of your own yet. Duplicate a shipped one in Settings." |
| a definition that cannot be drawn | its tab says the reason |
| a file the daemon does not use (`invalid`) | its tab says the daemon's reason |
| the canvas code cannot load or throws | the view's error boundary, the rest of the app stays |

All words of a workflow, a schedule and a trigger are set as text.

## 8. Tests

- `scripts/flows_unit.mjs` (node, TypeScript loaded by vite's `runnerImport`, no browser): the two functions with the 7 shipped
  definitions as the daemon answers them (`scripts/fixtures/flows-shipped-workflows.json`) and with made-up schedules and triggers.
- `scripts/test-flows-web.py` (headless Chrome, the mock API and a test daemon): runs the unit file; checks that the fixture is what
  the daemon answers today; the menu entry, the Map, the tabs (open, close, reorder, reload, deep link, gone workflow), the running
  mark, the side panel and the links, nothing draggable, the states of section 7, dark and light.
