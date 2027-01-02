// A checked flow laid out by our own layered layout (diagrams.md section 9.2), as the nodes and edges of the canvas
// (flow-canvas.md section 3). Pure. The library never places anything.
import type { Edge, Node } from "@xyflow/react";
import { layoutFlow } from "../diagram/flow/layout";
import type { EdgeKind, Flow, LabelBox, NodeBox, NodeKind, NodeTone, Point } from "../diagram/flow/types";

/** `error`: what the daemon refused about this box, shown on it. `ports`: the outcomes a wire leaves it on, each with an end of its
 * own (a flow); left out: one end. */
export type CanvasNodeData = { box: NodeBox; kind: NodeKind; tone?: NodeTone; error?: string; ports?: string[] };
/** `points` and `label` are the layout's line, used while both ends still stand at `from` and `to`. */
export type CanvasEdgeData = { kind: EdgeKind; text?: string; points: Point[]; label?: LabelBox; from: Point; to: Point };
export type CanvasNode = Node<CanvasNodeData, "flow">;
export type CanvasEdge = Edge<CanvasEdgeData, "flow">;

const KIND_WORD: Record<NodeKind, string> = {
  start: "start", step: "step", decision: "decision", service: "service", store: "store", external: "external", wait: "wait", ok: "success", fail: "failure",
};

export interface Ports {
  nodes: Record<string, string[]>;
  /** The end the edge of the same place in `flow.edges` leaves from; undefined: none of them. */
  edges: (string | undefined)[];
}

export function toCanvas(flow: Flow, ports?: Ports): { nodes: CanvasNode[]; edges: CanvasEdge[] } {
  const layout = layoutFlow(flow);
  const at = new Map(layout.nodes.map((n) => [n.id, n]));
  const nodes: CanvasNode[] = layout.nodes.map((box, i) => {
    const data = flow.nodes[i];
    return {
      id: box.id,
      type: "flow",
      position: { x: box.x, y: box.y },
      width: box.w,
      height: box.h,
      data: { box, kind: data.kind, tone: data.tone, ...(ports ? { ports: ports.nodes[box.id] ?? [] } : {}) },
      ariaRole: "button",
      // (`- `: a long name was broken after a hyphen so that it wraps there.)
      ariaLabel: [data.label.replace(/- /g, "-"), data.sub, KIND_WORD[data.kind]].filter(Boolean).join(", "),
    };
  });
  const edges: CanvasEdge[] = layout.edges.map((line) => {
    const e = flow.edges[line.index];
    const [a, b] = [at.get(e.from)!, at.get(e.to)!];
    return {
      id: `e${line.index}`,
      type: "flow",
      source: e.from,
      target: e.to,
      // A line that stands for no outcome leaves the first end: the library needs one to draw it.
      ...(ports ? { sourceHandle: ports.edges[line.index] ?? ports.nodes[e.from]?.[0] ?? null } : {}),
      ariaLabel: `${e.from} to ${e.to}${e.label ? `: ${e.label}` : ""}`,
      data: { kind: e.kind, text: e.label, points: line.points, label: line.label, from: { x: a.x, y: a.y }, to: { x: b.x, y: b.y } },
    };
  });
  return { nodes, edges };
}
