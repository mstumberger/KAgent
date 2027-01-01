import type { EdgeKind, Flow } from "./types";

const SAID: Record<EdgeKind, string> = { normal: "", async: " (async)", back: " (back)", fail: " (failed)" };

/** The nodes with their kind and group, then the arrows: the drawing's text description (diagrams.md section 9.3). */
export function describeFlow(flow: Flow): string {
  const name = new Map(flow.nodes.map((n) => [n.id, n.label]));
  const nodes = flow.nodes.map((n) => `${n.label}${n.sub ? `, ${n.sub}` : ""} (${n.kind}${n.group ? `, in ${n.group}` : ""})`);
  const edges = flow.edges.map((e) => `${name.get(e.from)} to ${name.get(e.to)}${e.label ? `: ${e.label}` : ""}${SAID[e.kind]}`);
  return [...nodes, ...edges].join("\n");
}
