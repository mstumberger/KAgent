// What stays lit (diagrams.md section 9.5): pure functions over the arrows. Every walk keeps the nodes it has seen, so a loop
// ends.
import type { Flow, FlowEdge } from "./types";

/** What the reader has chosen: one node, or the path between two. */
export type Choice = { node: string } | { from: string; to: string };

export interface Lit {
  nodes: Set<string>;
  /** Places in `Flow.edges`. */
  edges: Set<number>;
  /** The result in words, for the line under the drawing. */
  words: string;
}

type Next = Map<string, string[]>;

function neighbours(edges: FlowEdge[], back: boolean): Next {
  const out: Next = new Map();
  for (const e of edges) {
    const [a, b] = back ? [e.to, e.from] : [e.from, e.to];
    const list = out.get(a);
    if (list) list.push(b);
    else out.set(a, [b]);
  }
  return out;
}

/** `start` and everything reached from it, each with the node it was first reached from. */
function walk(next: Next, start: string): Map<string, string | null> {
  const seen = new Map<string, string | null>([[start, null]]);
  const queue = [start];
  for (let i = 0; i < queue.length; i++) {
    for (const to of next.get(queue[i]) ?? []) {
      if (seen.has(to)) continue;
      seen.set(to, queue[i]);
      queue.push(to);
    }
  }
  return seen;
}

/** Everything before the node (`before`) or after it, itself included. */
export const reach = (flow: Flow, node: string, before: boolean): Set<string> => new Set(walk(neighbours(flow.edges, before), node).keys());

/** The nodes of a shortest way along the arrows from `from` to `to`, or `null`. */
export function shortest(flow: Flow, from: string, to: string): string[] | null {
  const seen = walk(neighbours(flow.edges, false), from);
  if (!seen.has(to)) return null;
  const path = [to];
  for (let at = seen.get(to) ?? null; at !== null; at = seen.get(at) ?? null) path.push(at);
  return path.reverse();
}

/** The way between two chosen nodes, in whichever direction there is one: the shorter, from the first for equal ones. */
export function between(flow: Flow, a: string, b: string): string[] | null {
  const ab = shortest(flow, a, b);
  const ba = shortest(flow, b, a);
  if (ab && ba) return ba.length < ab.length ? ba : ab;
  return ab ?? ba;
}

const nameOf = (flow: Flow, id: string) => flow.nodes.find((n) => n.id === id)?.label ?? id;

export function litBy(flow: Flow, choice: Choice): Lit {
  const edges = new Set<number>();
  if ("node" in choice) {
    const before = reach(flow, choice.node, true);
    const after = reach(flow, choice.node, false);
    flow.edges.forEach((e, i) => {
      if (before.has(e.to) || after.has(e.from)) edges.add(i);
    });
    const words = `${nameOf(flow, choice.node)}: ${before.size - 1} before it, ${after.size - 1} after it`;
    return { nodes: new Set([...before, ...after]), edges, words };
  }
  const path = shortest(flow, choice.from, choice.to) ?? [choice.from];
  const step = new Map(path.slice(1).map((to, i) => [path[i], to]));
  flow.edges.forEach((e, i) => {
    if (e.from !== e.to && step.get(e.from) === e.to) edges.add(i);
  });
  const steps = path.length - 1;
  const words = `Path from ${nameOf(flow, choice.from)} to ${nameOf(flow, choice.to)}: ${steps} ${steps === 1 ? "step" : "steps"}`;
  return { nodes: new Set(path), edges, words };
}

/** The choice after a click or Enter on `node` (`null`: the background), and what has to be said beside the result. */
export function choose(flow: Flow, now: Choice | null, node: string | null): { choice: Choice | null; note: string } {
  if (node === null) return { choice: null, note: "" };
  if (!now) return { choice: { node }, note: "" };
  if ("node" in now ? now.node === node : now.from === node || now.to === node) return { choice: null, note: "" };
  // After a path the next click starts again.
  if (!("node" in now)) return { choice: { node }, note: "" };
  const path = between(flow, now.node, node);
  if (!path) return { choice: { node }, note: `No path between ${nameOf(flow, now.node)} and ${nameOf(flow, node)}. ` };
  return { choice: { from: path[0], to: path[path.length - 1] }, note: "" };
}
