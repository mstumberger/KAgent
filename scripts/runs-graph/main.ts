// The pure functions of a run's drawings (docs/specs/diagrams.md section 10) without a browser; scripts/runs_graph_web.py builds and runs this.
import { parseDiagram } from "../../web/src/components/diagram/data";
import { clockStep, formatClock, layoutWaterfall } from "../../web/src/components/diagram/waterfall";
import { planFlow } from "../../web/src/views/runs/graphData";
import { runTime } from "../../web/src/views/runs/timeData";
import type { Task, TaskState } from "../../web/src/views/runs/apiTypes";
import type { Run } from "../../web/src/views/runs/apiTypesRun";

const check = (name: string, ok: boolean, why = "") => console.log(`${ok ? "PASS" : "FAIL"} run drawn: ${name}${ok || !why ? "" : ` - ${why}`}`);
const same = (name: string, got: unknown, want: unknown) => check(name, JSON.stringify(got) === JSON.stringify(want), JSON.stringify(got));

const T0 = Date.parse("2026-11-28T09:00:00Z");
const at = (s: number) => new Date(T0 + s * 1000).toISOString();
const task = (id: string, state: TaskState, more: Partial<Task> = {}) => ({ id, title: `title ${id}`, state, round: 1, dependsOn: [], attempts: [], startedAt: null, endedAt: null, ...more }) as unknown as Task;
const attempt = (n: number, from: number, to: number | null, outcome: string | null = to === null ? null : "done") => ({ n, startedAt: at(from), endedAt: to === null ? null : at(to), outcome, worker: "subagent:implementer" });
const run = (tasks: Task[], state: Run["state"] = "working", more: Partial<Run> = {}) => ({ title: "r", state, tasks, updatedAt: at(1000), ...more }) as unknown as Run;

const STATES: [TaskState, string, string][] = [
  ["waiting", "wait", "-"], ["blocked", "wait", "-"], ["parked", "wait", "-"], ["implementing", "step", "active"], ["in_review", "step", "active"], ["changes", "step", "active"],
  ["joining", "step", "active"], ["needs_owner", "step", "attention"], ["done", "ok", "-"], ["failed", "fail", "-"], ["dropped", "step", "off"], ["stopped", "step", "off"],
];
const kinds = planFlow(STATES.map(([s], i) => task(`T${i}`, s)), "p")!;
same("each state has its kind and tone", kinds.nodes.map((n) => `${n.kind} ${n.tone ?? "-"}`), STATES.map(([, k, t]) => `${k} ${t}`));

const deps = planFlow([task("T1", "done"), task("T2", "waiting", { dependsOn: ["T1", "T1", "T2", "gone"], round: 2 })], "p")!;
same("an edge runs from the task needed first; unknown, own and repeated ids are skipped", deps.edges, [{ from: "T1", to: "T2", kind: "normal" }]);
same("the state word, with the round when it is over 1", deps.nodes.map((n) => n.sub), ["done", "waiting, round 2"]);
const long = planFlow([task("T1", "done", { title: "😀".repeat(80) })], "p")!.nodes[0].label;
check("a label is cut to 60 characters with an ellipsis", [...long].length === 60 && long.endsWith("…") && long.startsWith("T1 "));

const many = (n: number) => Array.from({ length: n }, (_, i) => task(`T${i}`, "waiting"));
check("40 tasks are drawn, 41 are not", planFlow(many(40), "p")?.nodes.length === 40 && planFlow(many(41), "p") === null);
const wired = (n: number) => many(20).map((t, i) => ({ ...t, dependsOn: Array.from({ length: i }, (_, k) => `T${k}`).slice(0, Math.max(0, Math.min(i, n - (i * (i - 1)) / 2))) }));
const edgesOf = (n: number) => wired(n).reduce((s, t) => s + t.dependsOn.length, 0);
check("60 edges are drawn, 61 are not", edgesOf(60) === 60 && edgesOf(61) === 61 && planFlow(wired(60), "p")?.edges.length === 60 && planFlow(wired(61), "p") === null);

// The waterfall.
const NOW = T0 + 2000_000;
const live = runTime(run([task("T1", "done", { startedAt: at(10), endedAt: at(70), attempts: [attempt(1, 10, 70)] }), task("T2", "implementing", { startedAt: at(70), attempts: [attempt(1, 70, 90, "failed"), attempt(2, 90, null)] })]), NOW)!;
const line = (s: { name: string; start: number; end?: number; status: string }) => `${s.start}-${s.end ?? "open"} ${s.status}`;
same("times are seconds from the first start, attempts under their task, open ones running", live.d.spans.map(line), ["0-60 ok", "0-60 ok", "60-open running", "60-80 error", "80-open running"]);
same("the attempts hang under their task", live.d.spans.map((s) => s.parent ?? "-"), ["-", "t0", "-", "t1", "t1"]);
check("open bars reach to now", live.open && live.d.now === 1990 && layoutWaterfall(live.d, 700).total === "total at least 33 min 10 s", layoutWaterfall(live.d, 700).total);
const over = runTime(run([task("T2", "implementing", { startedAt: at(70), attempts: [attempt(1, 70, null)] })], "stopped"), NOW)!;
same("in a run that is over, no end is cancelled up to updatedAt", [over.open, over.d.now ?? null, ...over.d.spans.map(line)], [false, null, "0-930 cancelled", "0-930 cancelled"]);
const broken = runTime(run([
  task("A", "done", { startedAt: "yesterday", endedAt: at(5) }),
  task("B", "done", { startedAt: at(0), endedAt: "soon" }),
  task("C", "done", { startedAt: at(100), endedAt: at(40) }),
  task("D", "done", { startedAt: at(9000), endedAt: at(9001) }),
  task("E", "done", { startedAt: at(2030), endedAt: at(2040) }),
  task("F", "done", { startedAt: at(100), endedAt: at(5000) }),
  task("G", "done", { startedAt: "?", endedAt: at(120), attempts: [attempt(1, 110, 120)] }),
]), NOW)!;
same("broken times: unreadable and future ones are left out, an end before its start has no length, ends are cut at now",
  broken.d.spans.map((s) => `${s.name.split(" ")[0]} ${line(s)}`),
  ["C 0-0 ok", "E 1900-1900 ok", "F 0-1900 ok", "G 10-20 ok", "attempt 10-20 ok"]);
check("no started task, no waterfall", runTime(run([task("T1", "waiting")]), NOW) === null);
const waits = runTime(run([task("T1", "parked", { startedAt: at(0), attempts: [attempt(1, 0, null)] })]), NOW)!;
check("a parked task says so in its name and is not said to be running", waits.d.spans[0].name === "T1 title T1 (parked)" && layoutWaterfall(waits.d, 700).rows[0].words.includes(": not over yet,"));
const big = (n: number, k: number) => Array.from({ length: n }, (_, i) => task(`T${i}`, "done", { startedAt: at(i), endedAt: at(i + 1), attempts: Array.from({ length: k }, (_, j) => attempt(j + 1, i, i + 1)) }));
const full = runTime(run(big(100, 1)), NOW)!;
const cut = runTime(run(big(101, 1)), NOW)!;
check("200 spans are all shown, over 200 the tasks only with a line", full.d.spans.length === 200 && full.note === "" && cut.d.spans.length === 101 && cut.note === "Too many to draw with their attempts: the tasks only.");
const huge = runTime(run(big(230, 0)), NOW)!;
check("over 200 tasks: the first 200, and the line says it", huge.d.spans.length === 200 && huge.note.includes("the first 200 tasks"));

same("times in words", [0, 12, 60, 249, 3600, 4320, 7199].map(formatClock), ["0 s", "12 s", "1 min", "4 min 9 s", "1 h", "1 h 12 min", "2 h"]);
same("tick steps", [0.4, 3, 12, 20, 45, 400, 2000, 4000, 30000, 100000].map(clockStep), [1, 5, 15, 30, 60, 600, 3600, 7200, 43200, 172800]);
const ticks = layoutWaterfall({ title: "t", type: "waterfall", evidence: "measured", unit: "s", clock: true, spans: [{ id: "a", name: "a", start: 0, end: 4320, status: "ok" }] }, 900);
check("the axis and the durations of a clock are in hours and minutes", ticks.rows[0].duration === "1 h 12 min" && ticks.ticks.every((t) => /^\d+ (s|min|h)( \d+ (s|min))?$/.test(t.label)), ticks.ticks.map((t) => t.label).join("|"));

const stored = { version: 1, title: "t", evidence: "measured" };
const w = parseDiagram({ ...stored, type: "waterfall", unit: "s", clock: true, now: 500, spans: [{ id: "a", name: "a", start: 0, end: 90, status: "ok" }] });
check("a stored waterfall cannot set clock or now, and draws as before", !!w && w.type === "waterfall" && w.clock === undefined && w.now === undefined && layoutWaterfall(w, 700).rows[0].duration === "90 s");
const f = parseDiagram({ ...stored, type: "flow", nodes: [{ id: "a", label: "a", kind: "step", tone: "active" }], edges: [] });
check("a stored flow cannot set a tone", !!f && f.type === "flow" && f.nodes[0].tone === undefined);
