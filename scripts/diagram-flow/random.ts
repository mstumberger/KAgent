// Random flows from a fixed seed, up to the limits of docs/specs/diagrams.md section 9.1. Each comes out of one of several shapes, so that
// the awkward ones (many edges between few nodes, long chains, many groups) are not left to luck.
import type { EdgeKind, Flow, FlowEdge, FlowNode, NodeKind } from "../../web/src/components/diagram/flow/types";

const NODE_KINDS: NodeKind[] = ["start", "step", "decision", "service", "store", "external", "wait", "ok", "fail"];
const EDGE_KINDS: EdgeKind[] = ["normal", "normal", "normal", "async", "back", "fail"];
const WORDS = "cache store the request daemon of a very long permission engine and sandbox".split(" ");
const SHAPES = ["mixed", "mixed", "forward", "any", "few", "chain", "star", "loose"] as const;

export function makeRandom(seed: number) {
  let state = seed;
  const random = () => { // mulberry32
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const int = (n: number) => Math.floor(random() * n);
  const pick = <T,>(list: readonly T[]) => list[int(list.length)];
  const text = (max: number): string => {
    const way = int(12);
    if (way === 0) return "漢".repeat(max);
    if (way === 1) return "W".repeat(max);
    if (way === 2) return "x";
    const all = Array.from({ length: way < 5 ? 30 : 1 + int(5) }, () => pick(WORDS)).join(" ");
    return all.slice(0, max).trim();
  };

  /** Every third name is as long as it may be. */
  const groupName = (k: number) => (k % 3 ? `group ${k}` : `${k} ${"group name ".repeat(4)}`.slice(0, 40).trim());

  return (full: boolean): Flow => {
    const shape = pick(SHAPES);
    const n = shape === "few" ? 2 + int(6) : full ? 40 : 1 + int(40);
    const m = full ? 60 : shape === "loose" ? int(6) : Math.min(60, int(Math.ceil(n * 1.8) + 1));
    const groups = full ? 1 + int(8) : int(3) ? 0 : 1 + int(8);
    const block = int(2) === 0; // groups of neighbours, or nodes thrown into groups
    const nodes = Array.from({ length: n }, (_, k): FlowNode => ({
      id: `n${k}`, label: text(60), kind: pick(NODE_KINDS),
      ...(int(3) === 0 && { sub: text(40) }),
      ...(groups > 0 && int(5) > 0 && { group: groupName(block ? Math.floor((k * groups) / n) : int(groups)) }),
    }));
    const looped = new Set<number>();
    const edges: FlowEdge[] = [];
    while (edges.length < m) {
      let [a, b] = [int(n), int(n)];
      if (shape === "chain") [a, b] = edges.length < n - 1 ? [edges.length, edges.length + 1] : [Math.min(a, b), Math.max(a, b)];
      else if (shape === "star") [a, b] = int(4) ? [0, b] : [a, 0];
      else if (shape === "forward") [a, b] = [Math.min(a, b), Math.max(a, b)];
      else if (shape === "mixed" && int(10)) b = Math.min(n - 1, a + 1 + int(6));
      if (a === b && (looped.has(a) || n === looped.size + 1)) {
        if (n === 1) break;
        b = (a + 1) % n;
      }
      if (a === b) looped.add(a);
      edges.push({ from: `n${a}`, to: `n${b}`, kind: pick(EDGE_KINDS), ...(int(full ? 2 : 3) === 0 && { label: text(60) }) });
    }
    return { title: "random", type: "flow", evidence: "illustrative", nodes, edges };
  };
}
