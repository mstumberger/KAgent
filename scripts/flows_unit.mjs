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

process.exit(failed ? 1 : 0);
