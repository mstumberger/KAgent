# The Flows section: tabs, the Map and pictures of workflows

Status: parts F1, F2a and F2 of the flow work (owner, 2027-01-02). F1 and F2a are the pictures (sections 1 to 8); F2 is editing by
drawing (sections 9 to 12): boxes are moved, wires drawn and deleted, and that changes what KAgent already has (workflow definitions,
schedules, triggers). It adds no new kind of step. Part F3c (section 13) draws and edits the graph flows of `flows.md` section 2; the
state of a live run on the canvas comes later.

Code: `web/src/views/flows/` (the view, the tabs, the two pure functions), `web/src/components/canvas/` (the canvas). Read with
`workflows.md` (definitions and schedules), `triggers.md` (event triggers), `diagrams.md` section 9 (the layout and the look) and
`brand.md` (tokens).

The canvas is also the editor of a flow diagram of an answer (`diagrams.md` section 13), in `edit` mode, without stored positions.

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
- `ui show flows` opens the view: `flows` is in the daemon's list of views (`crates/kagentd/src/ui.rs`).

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
  changed. In `view` nodes cannot be dragged or connected, edges cannot be focused, the Delete key removes nothing; selecting, zooming,
  panning, Fit, the minimap and keyboard focus work. In `edit` (section 9) the caller says what may be done by what it gives: a way to
  delete, to wire, to move, to add. `view` is what a tab shows while its stored positions cannot be read (section 10).
- `nodeTypes` and `edgeTypes` are constants outside the components.
- **First view.** The canvas fits its whole graph into itself, with a margin of 5% on each side and never larger than 1:1, once: when it is
  made and its boxes are measured. A canvas is made for each tab, and the Map's is made only when the workflows, the stored places and the
  triggers (or their refusal) are there, so the first view holds every box. After that the view is the owner's: it is fitted again only by
  the Fit button and by Tidy. A change of the graph (a move, a wire, a new box, a Save) does not fit, and neither does a change of the
  canvas's size (a side panel that opens, a resized window): the canvas is then narrower beside the panel, not under it, and panning reaches
  the rest.
- Positions come from our layered layout (`diagrams.md` section 9.2, `layoutFlow`), not from the library and not from a new
  dependency: a node is sized as the layout says and placed there unless the daemon keeps another place for it (section 10), and an edge follows the layout's line and label box while both its ends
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

- In the tab of a shipped workflow, selecting a step node shows a read-only panel with the step's fields (every field that is set, as
  text). Start, end and gate nodes show one line saying what they are. No selection: the workflow's description. In the tab of an own
  workflow the panel edits the draft (section 11).
- The panel has "Edit in Settings": `/settings/workflows/<name>`, where that workflow is selected.
- Settings -> Workflows has, for each workflow, "Open in Flows".

## 7. States

| State | What shows |
|---|---|
| loading | "Loading the workflows." |
| the daemon cannot be reached, or the list is refused | the reason and a "Try again" button; no canvas, no tab closed |
| the triggers cannot be read | the Map without them, and a line saying why |
| no own workflows | the Map shows the shipped ones and a line: "You have no workflows of your own yet. Duplicate a shipped one, or press + for a new one." |
| the stored positions cannot be read | the canvas in `view` mode with the automatic places, and a line saying why |
| a definition that cannot be drawn | its tab says the reason |
| a file the daemon does not use (`invalid`) | its tab says the daemon's reason |
| the canvas code cannot load or throws | the view's error boundary, the rest of the app stays |

All words of a workflow, a schedule and a trigger are set as text.

## 8. Tests

- `scripts/flows_unit.mjs` (node, TypeScript loaded by vite's `runnerImport`, no browser): the two functions with the 7 shipped
  definitions as the daemon answers them (`scripts/fixtures/flows-shipped-workflows.json`) and with made-up schedules and triggers.
- `scripts/test-flows-web.py` (headless Chrome, the mock API and a test daemon): runs the unit file; checks that the fixture is what
  the daemon answers today; the menu entry, the Map, the tabs (open, close, reorder, reload, deep link, gone workflow), the running
  mark, the side panel and the links, what may be moved and wired (sections 9 to 12), the states of section 7, dark and light.
- `scripts/flows_unit.mjs` also holds the history, the rule functions of both canvases, the draft changes and the keyboard wire's list.

## 9. The canvas in `edit` mode

- **Move.** Nodes are dragged. Shift, Ctrl or Meta with a click adds a node to the selection; Shift with a drag on the background draws
  a box. A selected node is moved with the arrow keys (Shift: faster).
- **Wire.** A wire is drawn from the lower end of a node (out) to the upper end of another (in). One function, `isValidConnection` of the
  canvas, asks the caller's rule `rule(source, target): string | null`; a sentence refuses the wire and is shown in the canvas's status
  line (`role="status"`) when the wire is let go.
- **Keyboard wire.** Select one node and press `w` (or the button "Wire"): a list "Wire from <node> to" opens with every other node;
  choosing asks the same rule. Escape closes it.
- **Delete.** The Delete or Backspace key, or the button "Delete", removes the selection. An edge is focusable and selectable (Tab, then
  Enter or Space). The caller decides what a deletion means and what cannot be deleted, and says why.
- **Undo and redo.** Ctrl+Z, Ctrl+Shift+Z (Meta on a Mac) and two buttons. The history is our own (`history.ts`): snapshots, at most
  100. A key typed in a field is not ours.
- **Tidy** places every node where our layered layout puts it, as one undo step.
- **Palette.** A list on the left of what the caller offers; a click adds the thing, a drag onto the canvas adds it at that place.
  An entry that cannot be used says why.
- The library's built-in texts are set through `ariaLabelConfig`.

## 10. Positions

- The daemon keeps them beside the definitions, never inside them: `<config>/flows/layouts/<name>.json` for a workflow and
  `<config>/flows/layouts/.map.json` for the Map (`config.md` section 17), written at once on every move, Tidy, undo and redo.
- `{"version": 1, "nodes": {"<node id>": {"x": 0, "y": 0}}}`: unknown fields are refused, at most 200 nodes, ids of 1 to 200
  characters without control characters, x and y finite and within -100000 to 100000. The name follows the rule of workflow names.
- A flow's places are in the same folder, under its name (a flow and a workflow never share one): `GET` and `PUT /api/flows/:name/layout`,
  404 for a flow that is not there or not valid. Deleting a flow deletes them; creating one removes what was left over under its name.
- A node without a stored place, or a stored place of a node that is gone, falls back to the automatic layout. No file: all automatic.
- Shipped workflows have positions too: a layout is not a definition.
- Deleting a workflow deletes its layout; duplicating copies it; creating a workflow removes a layout left over under its name.
- Routes: `GET` and `PUT /api/workflows/:name/layout`, `GET` and `PUT /api/flows/map/layout` (`api.md` section 13).

## 11. A workflow tab

- **Shipped**: read-only. Nodes may be moved and Tidy used; nothing is wired, added or deleted. A button "Duplicate" makes an own copy
  (`POST /api/workflows/:name/duplicate`) and opens it as a tab.
- **Own**: the canvas edits a **draft**, taken from `GET /api/workflows/:name` (the whole definition). Nothing is live until "Save",
  which sends `PUT /api/workflows/:name` as the form in Settings does. "Discard" returns to the saved one (itself one undo step). A tab
  with unsaved changes shows a dot. Closing it asks. Leaving the view keeps the drafts (they are still there on return); reloading or
  closing the window asks.
- The draft is changed by these only; everything else in the definition is kept as it is:

| What is drawn | What changes in the draft |
|---|---|
| a palette entry "planner", "implementer", "reviewer" (an unused role), or "summary", "push", "pull request" (an unused `do`) | that step, at its place in the order planner, implementer, reviewer, orchestrator (push, pull request, summary); at most 8 steps |
| the palette entry "Your approval" (a planner without `gate`), or deleting the gate node or a wire into or out of it | `gate: owner` added to or removed from the planner step |
| a wire from the reviewer down-out to the implementer | `on_changes: {back_to, max_rounds: 3, then: owner}` |
| deleting that wire | `on_changes` removed |
| selecting that wire | its `max_rounds`, 1 to 5, in the side panel |
| deleting a step node | the step removed (never the last one); a `back_to` that named it goes too |
| selecting a step node | the `StepCard` of Settings in the side panel (the same component) |
| no selection | the description in the side panel |

- Every other wire is fixed by the order of the steps and says so when it is drawn or deleted. Start and end cannot be deleted.
- The daemon's validator is the only judge. A refused Save shows its sentence above the canvas, and on the node it names
  (`steps[i]...`) that node is marked and carries the sentence, and its card shows it.
- "+" offers "New workflow": a name (the rule of workflow names), then `POST /api/workflows` with the smallest definition the validator
  accepts, `{name, description: "A new workflow.", steps: [{id: "wrap", role: "orchestrator", do: "summary"}]}`, and its tab.

## 12. The Map in `edit` mode

Changes are applied one by one, when made; each has an undo that calls the opposite route. Palette: "Schedule", "GitHub pull request";
each drops a node that is not saved yet, to be wired to one workflow.

| What is drawn | What is called |
|---|---|
| a wire from workflow A to workflow B | a form on the side (the trigger form, filled in: a run of A ended, start B; outcomes, goal, folder); Save: `POST /api/triggers`. The new trigger is off (`triggers.md` section 2), and the panel's switch turns it on |
| a wire from the new GitHub node to B | the same form with the source "a pull request changed on GitHub"; `POST /api/triggers` |
| a wire from the new Schedule node to B (no schedule yet) | the schedule card of Settings; `PUT /api/workflows/:name/schedule` |
| selecting a trigger's wire or GitHub node | its form and switch; `PUT /api/triggers/:id` |
| selecting a schedule's wire or node | its schedule card; `PUT` or `DELETE /api/workflows/:name/schedule` |
| deleting a trigger's wire or node, after a confirm | `DELETE /api/triggers/:id`; a wire of a trigger that names several source workflows takes only that one out (`PUT` of its source) |
| deleting a schedule's wire or node, after a confirm | `DELETE /api/workflows/:name/schedule` |

- A workflow node cannot be deleted here (Settings does that). "Any run" is not drawn from.
- A wire from a workflow to itself is allowed (a retry, for example "on failed") and is drawn as a loop at its node; the keyboard's list
  of targets offers the node itself then. The chain limit of `triggers.md` section 5 bounds it.
- A loop of run triggers through two or more workflows that name their sources is refused by the daemon (`triggers.md` section 2, rule 10)
  and, before the form, by the canvas's rule for the loops that hold whatever the folder is: "This makes a loop of runs that start each
  other (a -> b -> a)."
- Undo of a deleted trigger makes it again with the hash of the workflow as it was when it was deleted (the daemon refuses another one,
  409); it is switched on again only when it was on, nothing had changed since its approval, and the permission mode is the same.

## 13. A flow tab

A graph flow (`flows.md` section 2) is a tab like a workflow: same tab bar, same address `/flows/<name>` (the two never share a name),
same canvas, drafts, undo, Tidy and positions. The daemon's checks are the only judge; what the page checks is a help.

**Finding one.** The chooser behind "+" lists the flows after the workflows, each marked "Flow", and has "New flow" beside "New
workflow": a name (the rule of workflow names), then `POST /api/flows` with `{name, description: "A new flow.", nodes: [start, end
(result ok)], edges: [start to end]}`, and its tab. A flow's tab says "flow" after its name. A file in `invalid` shows the daemon's
reason. When the list of flows cannot be read a line says why and no tab closes. The Map does not draw flows.

**What is drawn.** One box per node: its id, and under it its kind in words (and the profile, workflow, skill or tool it names). The
shape and a mark tell start, end, decision and wait apart as well, never colour alone. Every edge carries its outcome as a label; an edge
with `max_rounds` is a back edge labelled `<outcome>, at most <n> rounds`; several edges from a node to itself are one line with the
labels joined. A `for_each` has a dashed line "for each item" to the node it runs; that line is the node's field, not an edge.

**Editing.** A box has one lower end per outcome of its kind (a `wait_owner`: per button), named at the end when there are several; a wire is drawn from an
outcome to a node. One outcome has one edge: a new wire replaces it. A wire that closes a loop starts with `max_rounds: 3`. From the
keyboard, `w` asks for the outcome first (when there are several) and then for the node. Selecting a wire edits its `max_rounds`.
Deleting a node deletes its edges; the start is not deleted.

**The palette** is the kinds of `GET /api/flows/node-kinds`, in its order; no kind and no field is listed in the page. A new node has the
id of its kind (`-2`, `-3` when taken) and only what its fields need to be there. A second start says why it cannot be added.

**The form** of the selected node is made from the `fields` of its kind:

| `type` | Control | Kept as |
|---|---|---|
| `id` | a text field, applied on Enter or on leaving it; renaming also changes the edges, the `node` fields and the references that name it, and its place | text |
| `text`, `template` | a field; a template is a text area with the references listed | text |
| `words` | one field per entry, with add and remove | list of texts |
| `number` | a number field | number; empty: the field is left out |
| `object` | a JSON text area with a parse check; while it is not a JSON object Save is off | object; empty: left out |
| `choice`, `choices` | a select, check boxes, of `values` | text, list |
| `reference` | a field that suggests the references to the fields of other nodes | text |
| `value` | its type (text, number, true or false) and the value | that type |
| `worker` | a select of the subagent profiles and coding agents | `{kind, profile}` |
| `model` | the model chooser (`chooser.md`); for a coding agent its own model name | text; empty: left out |
| `workflow`, `skill`, `tool`, `node` | a select of the workflows, the skills that are on, the route's `tools`, the other nodes | text |

A tool's arguments come with the list of the chosen tool's parameters from its schema (name, type, required, description). `required`,
`min` and `max` are shown and the field says when it breaks one. With nothing selected the panel holds the description and the budgets
of the run and of a task.

**Findings.** "Check" sends `POST /api/flows/:name/check`. The finding is listed in the panel and, when its sentence names a node (or an
edge), that box has a badge and the sentence, and its form shows it. A change clears it. The route answers the first problem only.

**Save** checks first; with a finding nothing is written. Else `PUT /api/flows/:name` with the whole draft. A refusal keeps the draft
and shows the daemon's sentence.

**Run** (off while the tab is unsaved) asks for a goal and a project and sends `POST /api/flows/:name/run`. The answer gives "Open run"
(the Runs view). A refusal is shown in the daemon's words. Schedules are not edited here: a workflow tab has no schedule control either.

Tests: `scripts/flows_unit.mjs` (the picture and the changes, every kind of `scripts/fixtures/flows-node-kinds.json`, which the suite
checks against the daemon) and `scripts/test-flows-web.py`.
