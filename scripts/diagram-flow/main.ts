// The checks of the flow layout without a browser; scripts/diagram_flow_web.py builds and runs this.
import { describeFlow } from "../../web/src/components/diagram/flow/describe";
import { layoutFlow } from "../../web/src/components/diagram/flow/layout";
import { bendLines } from "../../web/src/components/diagram/flow/tracks";
import type { Flow, FlowEdge, FlowLayout, FlowNode } from "../../web/src/components/diagram/flow/types";
import { testChecker } from "./broken";
import { checkFlow } from "./check";
import graphs from "./graphs.json";
import { testPaths } from "./paths";
import { makeRandom } from "./random";

const check = (name: string, ok: boolean, why = "") => console.log(`${ok ? "PASS" : "FAIL"} flow: ${name}${ok || !why ? "" : ` - ${why}`}`);
testChecker(check);
testPaths(check);

/** Every layout is made this often: all have to be the same, and the quickest is its time (the others also measure what else the machine does). */
const RUNS = 3;
let slowest = { ms: 0, name: "" };
/** What is wrong with the layout of `flow`, as text; "" when nothing is. */
function wrong(name: string, flow: Flow): { why: string; layout: FlowLayout | null; crossings: number; line: string } {
  try {
    const before = JSON.stringify(flow);
    let ms = Infinity;
    const runs = Array.from({ length: RUNS }, () => {
      const start = performance.now();
      const made = layoutFlow(flow);
      ms = Math.min(ms, performance.now() - start);
      return made;
    });
    const layout = runs[0];
    if (ms > slowest.ms) slowest = { ms, name };
    const r = checkFlow(flow, layout);
    const why = JSON.stringify(flow) !== before ? "the data was changed" : runs.some((l) => JSON.stringify(l) !== JSON.stringify(layout)) ? "a second run differs" : r.broken.slice(0, 3).map((b) => `${b.rule}: ${b.what}`).join("; ");
    return { why, layout, crossings: r.crossings, line: `${name}: crossings ${r.crossings}, bends ${r.bends}, small steps ${r.smallSteps}, lines over names ${r.titleHits}, ${layout.width}x${layout.height}, ${ms.toFixed(1)} ms` };
  } catch (e) {
    return { why: `crashed: ${String(e)}`, layout: null, crossings: 0, line: name };
  }
}

// one throwaway round, so that the times are not those of cold code
for (const flow of Object.values(graphs)) layoutFlow(flow as Flow);

let crossings = 0;
for (const [name, flow] of Object.entries(graphs)) {
  const r = wrong(name, flow as Flow);
  crossings += r.crossings;
  console.log(`INFO ${r.line}`);
  check(`${name} keeps every rule`, !r.why, r.why);
}
check(`the eight graphs have at most the trial's 31 crossings (${crossings})`, crossings <= 31);

const nodes = (n: number, more: (k: number) => Partial<FlowNode> = () => ({})) => Array.from({ length: n }, (_, k): FlowNode => ({ id: `n${k}`, label: `Node ${k}`, kind: "step", ...more(k) }));
const edges = (n: number, make: (k: number) => [number, number], more: (k: number) => Partial<FlowEdge> = () => ({})) =>
  Array.from({ length: n }, (_, k): FlowEdge => ({ from: `n${make(k)[0]}`, to: `n${make(k)[1]}`, kind: "normal", ...more(k) }));
const flow = (n: FlowNode[], e: FlowEdge[] = []): Flow => ({ title: "t", type: "flow", evidence: "illustrative", nodes: n, edges: e });
const long = (k: number) => ({ label: k % 2 ? "漢".repeat(60) : "a long label of words ".repeat(3).slice(0, 60).trim() });
const inGroups = (n: number) => (k: number) => ({ group: `g${k % n}` });
const LIMITS: Record<string, Flow> = {
  "one node": flow(nodes(1)),
  "one node with a loop and a label": flow(nodes(1, inGroups(1)), edges(1, () => [0, 0], long)),
  "40 nodes, no edges": flow(nodes(40, long)),
  "40 nodes, no edges, 8 groups": flow(nodes(40, inGroups(8))),
  "40 nodes, no edges, one group": flow(nodes(40, inGroups(1))),
  "60 labelled edges between two nodes, both ways": flow(nodes(2), edges(60, (k) => (k % 3 ? [0, 1] : [1, 0]), long)),
  "a loop with a label at every node of a chain": flow(nodes(30), edges(59, (k) => (k < 29 ? [k, k + 1] : [k - 29, k - 29]), long)),
  "a star of 39": flow(nodes(40, long), edges(60, (k) => [0, 1 + (k % 39)], long)),
  "a star inwards": flow(nodes(40, long), edges(60, (k) => [1 + (k % 39), 0], long)),
  "a ring of 40 with chords": flow(nodes(40), edges(60, (k) => (k < 40 ? [k, (k + 1) % 40] : [(k * 7) % 40, (k * 7 + 19) % 40]), long)),
  "a chain of 40 with long ways round": flow(nodes(40, inGroups(4)), edges(60, (k) => (k < 39 ? [k, k + 1] : [k - 39, 78 - k]), long)),
  "a chain of 40 with long ways round, 8 groups": flow(nodes(40, (k) => ({ group: `g${Math.floor(k / 5)}` })), edges(60, (k) => (k < 39 ? [k, k + 1] : [k - 39, 39 - ((k * 3) % 15)]), long)),
  "every node to every other among 8": flow(nodes(8, inGroups(8)), edges(56, (k) => [k % 8, (k + 1 + Math.floor(k / 8)) % 8])),
  "two sides that change places": flow(nodes(40, inGroups(2)), edges(60, (k) => [k % 20, 20 + ((k * 7 + 19) % 20)])),
  "names with the words of the language": flow([{ id: "constructor", label: "__proto__", kind: "step", group: "constructor" }, { id: "__proto__", label: "toString", kind: "ok", group: "__proto__" }], [{ from: "constructor", to: "__proto__", kind: "fail", label: "hasOwnProperty" }]),
};
for (const [name, f] of Object.entries(LIMITS)) {
  const r = wrong(name, f);
  console.log(`INFO ${r.line}`);
  check(`${name}: every rule is kept`, !r.why, r.why);
}

const COUNT = Number(process.env.FLOW_COUNT ?? 1000);
const next = makeRandom(Number(process.env.FLOW_SEED ?? 7));
const failures: string[] = [];
let sum = 0;
let most = 0;
for (let k = 0; k < COUNT; k++) {
  const r = wrong(`random ${k}`, next(k % 4 === 0));
  sum += r.crossings;
  most = Math.max(most, r.crossings);
  if (r.why) failures.push(`random ${k}: ${r.why}`);
}
check(`${COUNT} random graphs up to the limits keep every rule, and a second run is the same`, !failures.length, `${failures.length} do not: ${failures.slice(0, 5).join(" | ")}`);
console.log(`INFO random graphs: ${sum} crossings, at most ${most} in one`);
console.log(`INFO slowest layout: ${slowest.ms.toFixed(1)} ms (${slowest.name})`);
check("the slowest layout takes less than 100 ms", slowest.ms < 100, `${slowest.ms.toFixed(1)} ms (${slowest.name})`);

// Lines that change places: each comes down where another goes on, so one of them needs a second bend.
const swap = bendLines([{ x1: 0, x2: 100 }, { x1: 100, x2: 0 }, { x1: 50, x2: 50 }]).bends;
check("two lines that change places: one bends twice, on tracks above and below the other", swap[2].length === 0 && swap[0].length === 2 && swap[1].length === 1 && swap[0][0].track < swap[1][0].track && swap[1][0].track < swap[0][1].track);
const ring = bendLines([{ x1: 0, x2: 100 }, { x1: 100, x2: 200 }, { x1: 200, x2: 0 }]).bends;
check("three lines in a circle: one second bend opens it", ring.flat().length === 4 && ring.every((b) => b[0].x1 !== b[b.length - 1].x2));

const small = flow([{ id: "a", label: "API", sub: "axum", kind: "service", group: "Daemon" }, { id: "b", label: "Cache", kind: "store" }], [{ from: "a", to: "b", label: "look up", kind: "normal" }, { from: "b", to: "a", kind: "fail" }]);
check("the description lists the nodes, then the arrows", describeFlow(small) === "API, axum (service, in Daemon)\nCache (store)\nAPI to Cache: look up\nCache to API (failed)");
const up = layoutFlow(small).edges;
check("an arrow back up is drawn from its own start to its own end", up[0].points[0].y < up[0].points[up[0].points.length - 1].y && up[1].points[0].y > up[1].points[up[1].points.length - 1].y);
const back = layoutFlow(flow(nodes(3), [...edges(1, () => [2, 0], () => ({ kind: "back" })), ...edges(2, (k) => [k, k + 1])])).nodes;
check("the edge of kind back is the one that is turned", back[0].y < back[1].y && back[1].y < back[2].y);
