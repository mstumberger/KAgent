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

process.exit(failed ? 1 : 0);
