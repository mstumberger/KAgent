// Unit checks of the pure parts of the Flows view (flow-canvas.md sections 2, 4 and 5): the picture of a workflow, the Map, the
// tabs, and that the layout places what they make. Run by scripts/test-flows-web.py with node: the repo has no web test runner, so
// the TypeScript is loaded by the web build's own tool (vite). One "PASS name" or "FAIL name" line for each check.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { runnerImport } from "../web/node_modules/vite/dist/node/index.js";

const load = async (path) => (await runnerImport(fileURLToPath(new URL(`../web/src/${path}`, import.meta.url)), { configFile: false, logLevel: "error" })).module;
const { definitionToFlow } = await load("views/flows/definitionToFlow.ts");
const { mapToFlow, schedulesOf } = await load("views/flows/mapToFlow.ts");
const { parseTabs, closeTab, moveTab, idOfTab, tabOfId } = await load("views/flows/tabs.ts");
const { layoutFlow } = await load("components/diagram/flow/layout.ts");
const H = await load("components/canvas/history.ts");
const P = await load("components/canvas/positions.ts");
const K = await load("components/canvas/keys.ts");
const D = await load("views/flows/draft.ts");
const M = await load("views/flows/mapEdit.ts");
const G = await load("views/flows/flowGraph.ts");
const E = await load("views/flows/flowEdit.ts");
const C = await load("views/flows/flowCheck.ts");

// `GET /api/workflows` of a fresh daemon, the shipped definitions; the suite checks that it is what the daemon answers today.
const shipped = JSON.parse(readFileSync(new URL("fixtures/flows-shipped-workflows.json", import.meta.url), "utf8"));
const def = (name) => shipped.find((w) => w.name === name);

let failed = 0;
const check = (name, got, want = true) => {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"} unit: ${name}${ok ? "" : ` got ${JSON.stringify(got)}`}`);
};
const ids = (f) => f.nodes.map((n) => n.id);
const node = (f, id) => f.nodes.find((n) => n.id === id);
const edges = (f, kind) => f.edges.filter((e) => e.kind === kind).map((e) => [e.from, e.to, e.label ?? ""]);
const apart = (f) => {
  const boxes = layoutFlow(f).nodes;
  return boxes.length === f.nodes.length && boxes.every((a, i) => [a.x, a.y, a.w, a.h].every(Number.isFinite) && boxes.every((b, j) => i === j || a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y));
};

check("there are 7 shipped definitions", shipped.length, 7);
const pictures = shipped.map((w) => [w, definitionToFlow(w)]);
check("every shipped definition is drawn", pictures.filter(([, p]) => "error" in p).map(([w]) => w.name), []);
check("every shipped picture is laid out with no two nodes on each other", pictures.filter(([, p]) => !apart(p.flow)).map(([w]) => w.name), []);
check("each picture goes from start to end in the order of the steps", pictures.filter(([w, p]) => {
  const chain = p.flow.edges.filter((e) => e.kind === "normal");
  const order = ["start", ...w.steps.flatMap((s) => [`step:${s.id}`, ...(s.gate ? [`gate:${s.id}`] : [])]), "end"];
  return JSON.stringify(chain.map((e) => [e.from, e.to])) !== JSON.stringify(order.slice(1).map((to, i) => [order[i], to]));
}).map(([w]) => w.name), []);

const pir = definitionToFlow(def("plan-implement-review")).flow;
check("plan-implement-review: the nodes", ids(pir), ["start", "step:plan", "gate:plan", "step:build", "step:review", "step:wrap", "end"]);
check("plan-implement-review: exactly one back edge, from review to build", edges(pir, "back"), [["step:review", "step:build", "changes, at most 3 rounds"]]);
check("plan-implement-review: the gate waits after the planner", [node(pir, "gate:plan").kind, node(pir, "gate:plan").label], ["wait", "You approve the plan"]);
check("a step is its id and role, with the worker under it", [node(pir, "step:plan").label, node(pir, "step:plan").sub], ["plan (planner)", "subagent planner"]);
check("for each task with its parallel number", node(pir, "step:build").sub, "subagent implementer · for each task, parallel 1");
check("for each task without a number", node(pir, "step:review").sub, "subagent reviewer · for each task");
check("a do step is a node of its own", [node(pir, "step:wrap").label, node(pir, "step:wrap").sub, node(pir, "step:wrap").kind], ["summary", "wrap (orchestrator)", "service"]);
check("the marks have their kinds", [node(pir, "start").kind, node(pir, "end").kind], ["start", "ok"]);
check("review-only and plan-only have no back edge", ["review-only", "plan-only"].map((n) => edges(definitionToFlow(def(n)).flow, "back").length), [0, 0]);
check("the three implement-review workflows have one back edge each", ["implement-review", "implement-review-coder", "implement-review-ticket", "team-ticket"].map((n) => edges(definitionToFlow(def(n)).flow, "back").length), [1, 1, 1, 1]);
check("a coding agent is named as one", node(definitionToFlow(def("implement-review-coder")).flow, "step:build").sub, "coder claude-edit · for each task");
check("a step of a team has no worker of its own", node(definitionToFlow(def("team-ticket")).flow, "step:build").sub, "a team member · for each task, parallel 3");

const step = (id, role, more = {}) => ({ id, role, ...more });
const own = definitionToFlow({ name: "own", description: "d", steps: [step("build", "implementer", { worker: { kind: "subagent", profile: "i" }, model: "p::m", for_each: "task" }), step("send", "orchestrator", { do: "push" }), step("open", "orchestrator", { do: "pull_request" })] });
check("a model is named", node(own.flow, "step:build").sub, "subagent i · model p::m · for each task");
check("push and pull request are nodes of their own", [node(own.flow, "step:send").label, node(own.flow, "step:open").label], ["push", "pull request"]);
check("one round is said in the singular", edges(definitionToFlow({ name: "x", description: "d", steps: [step("a", "implementer"), step("b", "reviewer", { on_changes: { back_to: "a", max_rounds: 1, then: "owner" } })] }).flow, "back")[0][2], "changes, at most 1 round");
const bad = (steps) => definitionToFlow({ name: "x", description: "d", steps }).error ?? "";
check("no steps cannot be drawn", bad([]), "The definition has no steps.");
check("two steps with one id cannot be drawn", bad([step("a", "planner"), step("a", "reviewer")]), "Two steps have the id 'a'.");
check("changes sent back to no step cannot be drawn", bad([step("r", "reviewer", { on_changes: { back_to: "gone", max_rounds: 2, then: "owner" } })]), "Step 'r' sends changes back to 'gone', which is not a step.");
check("a step without a shape cannot be drawn", bad([{ nothing: true }]), "A step of the definition has no id or no role.");
check("a definition without a list of steps cannot be drawn", definitionToFlow({ name: "x" }).error, "The definition has no steps.");

const sched = (more = {}) => ({ id: "task_wf_a", enabled: true, scheduleText: "every day at 08:00", goal: "g", project: "/p", nextRun: null, problem: null, runs: [], ...more });
const row = (name, more = {}) => ({ name, description: "d", shipped: true, steps: [], schedule: null, ...more });
const run = (id, from, to, more = {}) => ({ id, workflow: to, enabled: true, source: { type: "run", workflows: from, outcomes: ["done"], project: null }, ...more });
const gh = (id, to, more = {}) => ({ id, workflow: to, enabled: true, source: { type: "github", repositories: ["me/app", "me/lib"], events: ["pr_opened", "checks_failed"], labels: [], branches: [], ignoreBots: true, ignoreDrafts: true, pollMinutes: 10 }, ...more });
const drawn = mapToFlow(shipped, schedulesOf(shipped), []);
check("the Map of the shipped workflows is one node each, named", [drawn.flow.nodes.map((n) => n.label.replace(/- /g, "-")), drawn.flow.edges.length], [shipped.map((w) => w.name), 0]);
check("a long name breaks after a hyphen", node(drawn.flow, "w:plan-implement-review").label, "plan-implement- review");
check("each node stands for its workflow", Object.values(drawn.workflows), shipped.map((w) => w.name));
const rows = [row("a", { schedule: sched() }), row("b", { shipped: false, schedule: sched({ enabled: false, scheduleText: "weekly" }) }), row("c")];
const m = mapToFlow(rows, schedulesOf(rows), [
  run("t1", ["a"], "b"),
  run("t2", ["a", "b"], "c", { enabled: false, source: { type: "run", workflows: ["a", "b"], outcomes: ["done", "failed", "stopped"], project: null } }),
  run("t3", [], "a", { source: { type: "run", workflows: [], outcomes: ["done", "failed"], project: null } }),
  gh("t4", "c"),
  run("t5", ["gone"], "a"),
]);
check("shipped and own are told apart", [node(m.flow, "w:a").sub, node(m.flow, "w:b").sub], ["shipped", "yours"]);
check("a schedule is a node wired to its workflow", [node(m.flow, "sch:a").kind, node(m.flow, "sch:a").sub, m.flow.edges.some((e) => e.from === "sch:a" && e.to === "w:a")], ["start", "every day at 08:00", true]);
check("a schedule that is off says so and is muted", [node(m.flow, "sch:b").sub, node(m.flow, "sch:b").tone], ["weekly, off", "off"]);
const wires = m.flow.edges.map((e) => `${e.from}>${e.to}:${e.label ?? ""}`);
check("a run trigger is an edge from the source workflow with its condition", wires.includes("w:a>w:b:on ok"));
check("each source workflow has its edge, and a trigger that is off says so", [wires.includes("w:a>w:c:on ok, failed or stopped, off"), wires.includes("w:b>w:c:on ok, failed or stopped, off")], [true, true]);
check("a trigger of any run starts from one node", [node(m.flow, "any").label, wires.includes("any>w:a:on ok or failed")], ["Any run", true]);
check("a GitHub trigger is a node wired to its workflow", [node(m.flow, "trg:t4").label, node(m.flow, "trg:t4").sub, wires.includes("trg:t4>w:c:on opened, checks failed")], ["GitHub pull request", "me/app, me/lib", true]);
check("a workflow that is not there is shown as such", [node(m.flow, "w:gone").kind, node(m.flow, "w:gone").sub, "w:gone" in m.workflows], ["fail", "not usable", false]);
check("the Map is laid out with no two nodes on each other", apart(m.flow));
const loops = mapToFlow([row("a")], [], [run("t1", ["a"], "a"), run("t2", ["a"], "a", { source: { type: "run", workflows: ["a"], outcomes: ["failed"], project: null } })]);
check("two triggers of a workflow to itself are one arrow", [loops.flow.edges.map((e) => e.label), apart(loops.flow)], [["on ok; on failed"], true]);

check("stored tabs that are not tabs are ignored", [parseTabs("nonsense"), parseTabs(null), parseTabs('{"open":["a","a","../x",3],"active":"b"}')], [{ open: [], active: "" }, { open: [], active: "" }, { open: ["a"], active: "" }]);
check("closing a tab goes to its left neighbour", [closeTab(["a", "b", "c"], "b"), closeTab(["a", "b"], "a")], [{ open: ["a", "c"], next: "a" }, { open: ["b"], next: "" }]);
check("a tab moves to where it is dropped", [moveTab(["a", "b", "c"], "c", "a"), moveTab(["a", "b", "c"], "a", "c"), moveTab(["a"], "z", "a")], [["c", "a", "b"], ["b", "c", "a"], ["a"]]);
check("the Map has an address no workflow can have", [idOfTab(""), tabOfId(".map"), tabOfId("a"), tabOfId(null)], [".map", "", "a", null]);

// Undo and redo (flow-canvas.md section 9).
let h = H.begin({ n: 0 });
check("history: nothing to undo or redo at the start", [H.canUndo(h), H.canRedo(h)], [false, false]);
h = H.push(H.push(h, { n: 1 }), { n: 2 });
check("history: the same snapshot is no change", H.push(h, { n: 2 }), h);
check("history: undo twice, redo once", H.redo(H.undo(H.undo(h))).present, { n: 1 });
check("history: a change after an undo drops what was undone", [H.canRedo(H.push(H.undo(h), { n: 5 })), H.push(H.undo(h), { n: 5 }).past], [false, [{ n: 0 }, { n: 1 }]]);
check("history: undo at the start changes nothing", H.undo(H.begin({ n: 0 })).present, { n: 0 });
let long = H.begin(0);
for (let i = 1; i <= 150; i++) long = H.push(long, i);
check("history: at most 100 steps back", [long.past.length, long.past[0]], [H.LIMIT, 50]);

// Places (section 10).
const boxes = [{ id: "a", position: { x: 0, y: 0 } }, { id: "b", position: { x: 10.4, y: 20 } }];
check("a kept place wins, the rest stay where the layout put them", P.place(boxes, { a: { x: 5, y: 6 }, gone: { x: 1, y: 1 } }).map((n) => n.position), [{ x: 5, y: 6 }, { x: 10.4, y: 20 }]);
check("Tidy writes the layout's places, rounded", P.tidied(boxes), { a: { x: 0, y: 0 }, b: { x: 10, y: 20 } });
check("only what really moved is a move", P.movedFrom(boxes, { a: { x: 0.2, y: 0 }, b: { x: 30.6, y: 20 }, z: { x: 1, y: 1 } }), { b: { x: 31, y: 20 } });

// Keys and the keyboard wire.
const key = (k, more = {}) => ({ key: k, ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...more });
check("keys: undo, redo, delete, wire", [K.commandOf(key("z", { ctrlKey: true }), false), K.commandOf(key("Z", { ctrlKey: true, shiftKey: true }), false), K.commandOf(key("Delete"), false), K.commandOf(key("Backspace"), false), K.commandOf(key("w"), false), K.commandOf(key("w", { ctrlKey: true }), false)], ["undo", "redo", "delete", "delete", "wire", null]);
check("keys: what is typed in a field is the field's", [K.commandOf(key("Delete"), true), K.commandOf(key("z", { ctrlKey: true }), true)], [null, null]);
check("a keyboard wire goes to any other box", K.wireTargets(boxes, "a").map((n) => n.id), ["b"]);

// What drawing does to a definition (section 11).
const full = def("plan-implement-review");
const roles = (d) => d.steps.map((s) => s.do ?? s.role);
const noBack = D.remove(full, [], [{ source: "step:review", target: "step:build" }]);
check("deleting the back wire removes on_changes", [noBack.refused, noBack.def.steps[2].on_changes], ["", null]);
check("the back wire can be drawn from the reviewer to the implementer only", [D.wireRule(noBack.def, "step:review", "step:build"), D.wireRule(noBack.def, "step:build", "step:review"), D.wireRule(noBack.def, "step:plan", "step:build"), D.wireRule(noBack.def, "start", "end")], [null, D.FIXED_WIRE, D.FIXED_WIRE, D.FIXED_WIRE]);
check("there is one back wire", D.wireRule(full, "step:review", "step:build"), "review already sends changes back to build: delete that wire first.");
check("drawing it sets on_changes", D.wire(noBack.def, "step:review", "step:build").steps[2].on_changes, { back_to: "build", max_rounds: 3, then: "owner" });
check("a refused wire changes nothing", D.wire(noBack.def, "step:plan", "step:build"), noBack.def);
check("its rounds are 1 to 5", [D.setRounds(full, 2, 5).steps[2].on_changes.max_rounds, D.setRounds(full, 2, 6), D.setRounds(full, 2, 0)], [5, full, full]);
const noGate = D.remove(full, ["gate:plan"], []).def;
check("deleting the approval removes the gate, by node or by wire", [noGate.steps[0].gate, D.remove(full, [], [{ source: "step:plan", target: "gate:plan" }]).def.steps[0].gate, D.remove(full, [], [{ source: "gate:plan", target: "step:build" }]).def.steps[0].gate], [null, null, null]);
check("the palette puts the approval back", [D.addable(noGate).map((a) => a.id), D.add(noGate, "gate").steps[0].gate], [["do:push", "do:pull_request", "gate"], "owner"]);
check("every other wire is fixed and says so", [D.remove(full, [], [{ source: "step:build", target: "step:review" }]).refused, D.remove(full, [], [{ source: "step:build", target: "step:review" }]).def], [D.FIXED_WIRE, full]);
check("start and end stay", [D.remove(full, ["start", "end"], []).refused, D.remove(full, ["start"], []).def], ["The start and the end of a run cannot be deleted.", full]);
const noBuild = D.remove(full, ["step:build"], []).def;
check("a step that goes takes the back wire that named it", [roles(noBuild), noBuild.steps[1].on_changes], [["planner", "reviewer", "summary"], null]);
check("the last step stays", D.remove(D.smallest("x"), ["step:wrap"], []), { def: D.smallest("x"), refused: "A workflow has at least one step." });
check("the smallest definition offers every role and do step", D.addable(D.smallest("x")).map((a) => a.id), ["role:planner", "role:implementer", "role:reviewer", "do:push", "do:pull_request"]);
let built = D.smallest("x");
for (const item of ["role:reviewer", "do:pull_request", "role:planner", "do:push", "role:implementer"]) built = D.add(built, item);
check("each step is added at its place in the order", roles(built), ["planner", "implementer", "reviewer", "push", "pull_request", "summary"]);
check("a used role is not offered again, and its item does nothing", [D.addable(built), D.add(built, "role:planner")], [[], built]);
check("other fields of the definition are kept", D.add({ ...D.smallest("x"), checks: [{ name: "c", argv: ["true"] }], team: [1] }, "role:planner").team, [1]);
const renamed = D.setStep(full, 1, { ...full.steps[1], id: "make" });
check("renaming the implementer takes the back wire along", renamed.steps[2].on_changes.back_to, "make");

// The Map (section 12).
check("each wire of the Map says what it stands for", [m.wires.length === m.flow.edges.length, m.wires[m.flow.edges.findIndex((e) => e.from === "sch:a")], m.wires[m.flow.edges.findIndex((e) => e.from === "w:a" && e.to === "w:c")], loops.wires], [true, { type: "schedule", workflow: "a" }, { type: "trigger", ids: ["t2"], from: "a" }, [{ type: "trigger", ids: ["t1", "t2"], from: "a" }]]);
const full_ = (id, name, from, to, more = {}) => ({ ...run(id, from, to), name, project: "/p", ...more });
const chain = [full_("t1", "ab", ["a"], "b"), full_("t2", "bc", ["b"], "c")];
check("a loop of named run triggers is found", [M.loopOf(chain, "c", "a"), M.loopOf(chain, "b", "a"), M.loopOf(chain, "a", "a"), M.loopOf(chain, "a", "c")], [["c", "a", "b", "c"], ["b", "a", "b"], null, null]);
check("a workflow may retry itself, and the keyboard offers it", [M.mapRule({ rows: [row("a")], triggers: [full_("t", "again", ["a"], "a")] }, "w:a", "w:a"), M.loopOf([full_("t", "again", ["a"], "a")], "a", "b"), K.wireTargets(boxes, "a", () => null).map((n) => n.id), K.wireTargets(boxes, "a", () => "no").map((n) => n.id)], [null, null, ["a", "b"], ["b"]]);
check("any run is no part of a loop, and a folder that may differ is left to the daemon", [M.loopOf([full_("t", "x", [], "b")], "b", "a"), M.loopOf([full_("t", "x", ["a"], "b", { source: { type: "run", workflows: ["a"], outcomes: ["done"], project: "/srv" } })], "b", "a")], [null, null]);
const mdata = { rows: [row("a", { schedule: sched() }), row("b"), row("c")], triggers: chain };
check("the Map's rule", [M.mapRule(mdata, "w:b", "w:c"), M.mapRule(mdata, "w:c", "w:a"), M.mapRule(mdata, M.NEW_SCHEDULE, "w:b"), M.mapRule(mdata, M.NEW_SCHEDULE, "w:a"), M.mapRule(mdata, M.NEW_GITHUB, "w:a"), M.mapRule(mdata, "any", "w:a"), M.mapRule(mdata, "w:a", "sch:a")], [null, "This makes a loop of runs that start each other (c -> a -> b -> c).", null, "a has a schedule already: select it to change it.", null, "A wire starts at a workflow, or at a box added from the list.", "A wire goes into a workflow."]);
const two = { rows: mdata.rows, triggers: [full_("t9", "both", ["a", "b"], "c")] };
check("a wire of a trigger with several sources takes only that one out", M.removals(two, [], [{ type: "trigger", ids: ["t9"], from: "a" }]).list, [{ kind: "source", id: "t9", from: "a" }]);
check("boxes and wires that are deleted", M.removals(mdata, ["sch:a", "trg:t1", "w:b"], [{ type: "trigger", ids: ["t1"], from: "a" }, { type: "schedule", workflow: "a" }]), { list: [{ kind: "schedule", workflow: "a" }, { kind: "trigger", id: "t1" }], refused: "A workflow is deleted in Settings, not here." });
check("a new trigger's name is free and fits", [M.triggerName([{ name: "a-then-b" }], "a", "b"), M.triggerName([], "a".repeat(64), "b").length], ["a-then-b-2", 60]);

// Graph flows (flow-canvas.md section 13). The kinds are what `GET /api/flows/node-kinds` answers; the suite checks that.
const kinds = JSON.parse(readFileSync(new URL("fixtures/flows-node-kinds.json", import.meta.url), "utf8"));
const info = (kind) => kinds.find((k) => k.kind === kind);
// A value for every field of every kind: nothing of a node may be lost on the way.
const WORKER = { kind: "subagent", profile: "implementer" };
const SAMPLE = { by: ["hand", "schedule"], workflow: "plan-only", goal: "Do {{input.goal}}", worker: WORKER, model: "ollama::qwen3:14b", prompt: "Read {{nodes.other.text}}", skill: "notes", tool: "read_file",
  args: { path: "/tmp/a" }, list: "nodes.other.fields.items", node: "other", parallel: 2, to: "new", title: "Report", text: "See {{nodes.other.fields.risk}}", argv: ["./t.sh", "a b"], cwd: "sub", timeout: 60, env: ["CI"],
  field: "nodes.other.fields.risk", op: "gt", value: 4, buttons: ["Yes please", "No"], result: "failed" };
const filled = (k) => Object.fromEntries([["id", "one"], ["kind", k.kind], ...k.fields.filter((f) => f.name !== "id").map((f) => [f.name, SAMPLE[f.name]])]);
check("there is a value for every field the route lists", kinds.flatMap((k) => k.fields.map((f) => f.name)).filter((n) => n !== "id" && SAMPLE[n] === undefined), []);
const byKey = (o) => Object.fromEntries(Object.entries(o).sort(([a], [b]) => a.localeCompare(b)));
const around = (n) => ({ name: "f", description: "d", budget: { run: { requests: 9 } }, nodes: [n, { id: "other", kind: "worker", worker: WORKER, prompt: "p" }], edges: [] });
for (const k of kinds) {
  const def = around(filled(k));
  const picture = G.flowPicture(def, kinds);
  const built = k.fields.filter((f) => f.name !== "id").reduce((d, f) => E.setField(d, "one", f.name, SAMPLE[f.name], kinds), around({ ...E.newNode(around({ id: "x", kind: "end" }), k), id: "one" }));
  const made = built.nodes[0];
  const moved = E.setField(E.renameNode(E.renameNode(def, "one", "two", kinds), "two", "one", kinds), "one", "id", "one", kinds);
  check(`${k.kind}: drawn with an end per outcome, filled field by field and renamed there and back, nothing is lost`,
    [picture.flow.nodes[0].id, picture.ports.one, byKey({ ...made, id: "one" }), moved],
    ["one", k.kind === "wait_owner" ? SAMPLE.buttons : k.outcomes, byKey(filled(k)), def]);
}
const smallest = E.smallestFlow("f");
check("a new flow is a start and an end", [smallest.nodes.map((n) => n.kind), smallest.edges], [["start", "end"], [{ from: "start", to: "end" }]]);
check("a second start cannot be added, and a full flow takes nothing", [E.addable(smallest, kinds, 40).filter((a) => a.why).map((a) => a.id), E.addable(smallest, kinds, 2).every((a) => a.why)], [["start"], true]);
const added = E.addNode(E.addNode(smallest, info("worker")).def, info("worker"));
check("a new node has the id of its kind", [added.id, E.addNode(smallest, info("for_each")).id, E.addNode(smallest, info("wait_owner")).def.nodes.at(-1).buttons], ["worker-2", "for-each", ["Continue"]]);
let flow = E.wire(added.def, "start", "worker", "ok");
check("one outcome has one edge: a new wire takes the place of the old one", flow.edges, [{ from: "start", to: "worker" }]);
flow = E.wire(E.wire(flow, "worker", "worker-2", "ok"), "worker-2", "worker", "failed");
check("a wire that closes a loop gets a limit", flow.edges.at(-1), { from: "worker-2", to: "worker", on: "failed", max_rounds: 3 });
check("why a wire is refused", [E.wireRule(flow, "end", "worker", undefined), E.wireRule(flow, "worker", "start", "ok"), E.wireRule(flow, "worker", "worker-2", "ok")],
  ["An end has no next node.", "Nothing leads back to the start.", "worker goes to worker-2 on ok already."]);
const drawnFlow = G.flowPicture(flow, kinds);
check("edges carry their outcome, a back edge its rounds", drawnFlow.flow.edges.map((e) => [e.label, e.kind]), [["ok", "normal"], ["ok", "normal"], ["failed, at most 3 rounds", "back"]]);
check("rounds are set and taken away", [E.setRounds(flow, 2, 5).edges[2].max_rounds, "max_rounds" in E.setRounds(flow, 2, undefined).edges[2]], [5, false]);
const selfish = { ...added.def, edges: [{ from: "worker", to: "worker", max_rounds: 2 }, { from: "worker", to: "worker", on: "failed", max_rounds: 1 }] };
check("two loops of one node are one line", [G.flowPicture(selfish, kinds).flow.edges.map((e) => e.label), G.flowPicture(selfish, kinds).refs], [["ok, at most 2 rounds; failed, at most 1 round"], [{ edges: [0, 1] }]]);
check("a for each has a line to the node it runs", G.flowPicture(around({ id: "one", kind: "for_each", node: "other", list: "" }), kinds).refs, [{ each: "one" }]);
check("a node takes its edges with it, the start stays", E.removeFlow(flow, ["worker", "start"], []), { def: { ...flow, nodes: flow.nodes.filter((n) => n.id !== "worker"), edges: [] }, refused: "A flow has exactly one start node: it cannot be deleted." });
check("an edge is deleted alone", E.removeFlow(flow, [], [2]).def.edges.length, 2);
const ask = { ...E.smallestFlow("f"), nodes: [{ id: "ask", kind: "wait_owner", text: "t", buttons: ["A", "B"] }, { id: "end", kind: "end", result: "ok" }], edges: [{ from: "ask", to: "end", on: "A" }, { from: "ask", to: "end", on: "B" }] };
check("edges follow a button that is renamed and go with one that is gone", [E.setField(ask, "ask", "buttons", ["A", "C"], kinds).edges.map((e) => e.on), E.setField(ask, "ask", "buttons", ["B"], kinds).edges.map((e) => e.on)], [["A", "C"], ["B"]]);
const refs = around({ id: "one", kind: "notify", text: "{{nodes.other.text}} and {{nodes.other.fields.x}}" });
check("a renamed node is followed by the references to it", E.renameNode(refs, "other", "that", kinds).nodes[0].text, "{{nodes.that.text}} and {{nodes.that.fields.x}}");
check("an id that is taken or not one is refused", [E.idProblem(refs, "one", "other"), E.idProblem(refs, "one", "No"), E.renameNode(refs, "one", "other", kinds) === refs], ["This id is used already.", "An id is lower case letters, digits and hyphens, at most 64.", true]);
check("the node a finding names", ["node `other`: `prompt` is 1 to 8000 characters", "edge `one` -> `x`: there is no node `x`", "the loop `other` -> `one` -> `other` has no edge with max_rounds", "node 2 (`other`): unknown field `colour`", "node 1: missing field `id`", "a flow has exactly one start node, not 0", "node `ghost`: x"].map((s) => C.nodeOfFinding(s, refs)),
  ["other", "one", "other", "other", "one", "", ""]);
const f = (type, extra) => ({ name: "v", type, required: true, ...extra });
check("what a field says about itself", [C.fieldProblem(f("text"), {}), C.fieldProblem(f("template", { min: 1, max: 3 }), { v: "abcd" }), C.fieldProblem(f("number", { min: 1, max: 4 }), { v: 9 }), C.fieldProblem(f("words", { min: 1, max: 4 }), { v: ["a"] }), C.fieldRule(f("text", { min: 1, max: 5 }))],
  ["Required.", "At most 3 characters.", "At most 4.", "", "Required, 1 to 5"]);

process.exit(failed ? 1 : 0);
