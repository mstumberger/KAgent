// The page's own check of a stored flow (diagrams.md section 9.1), with every limit of the daemon's. The stored form has its
// defaults filled in, so every node and arrow has its kind.
import type { EdgeKind, FlowEdge, FlowNode, NodeKind } from "./types";

const NODE_KINDS: readonly string[] = ["step", "start", "decision", "service", "store", "external", "wait", "ok", "fail"];
const EDGE_KINDS: readonly string[] = ["normal", "async", "back", "fail"];
const MAX_NODES = 40;
const MAX_EDGES = 60;
const MAX_GROUPS = 8;
const ID = /^[A-Za-z0-9._-]{1,40}$/;

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === "object" && v !== null && !Array.isArray(v);
/** A text of 1 to `max` characters that is not only spaces. */
const text = (v: unknown, max: number): v is string => typeof v === "string" && v.trim().length > 0 && [...v].length <= max;
const optional = (v: unknown, max: number): v is string | undefined => v === undefined || text(v, max);

function flowNodes(v: unknown): FlowNode[] | null {
  if (!Array.isArray(v) || v.length < 1 || v.length > MAX_NODES) return null;
  const out: FlowNode[] = [];
  for (const n of v) {
    if (!isObj(n) || typeof n.id !== "string" || !ID.test(n.id) || !text(n.label, 60)) return null;
    if (!optional(n.sub, 40) || !optional(n.group, 40) || !NODE_KINDS.includes(n.kind as string)) return null;
    out.push({ id: n.id, label: n.label, sub: n.sub, kind: n.kind as NodeKind, group: n.group });
  }
  if (new Set(out.map((n) => n.id)).size !== out.length) return null;
  return new Set(out.flatMap((n) => (n.group === undefined ? [] : [n.group]))).size <= MAX_GROUPS ? out : null;
}

function flowEdges(v: unknown, ids: ReadonlySet<string>): FlowEdge[] | null {
  if (!Array.isArray(v) || v.length > MAX_EDGES) return null;
  const out: FlowEdge[] = [];
  const loops = new Set<string>();
  for (const e of v) {
    if (!isObj(e) || typeof e.from !== "string" || typeof e.to !== "string" || !ids.has(e.from) || !ids.has(e.to)) return null;
    if (!optional(e.label, 60) || !EDGE_KINDS.includes(e.kind as string)) return null;
    if (e.from === e.to) {
      if (loops.has(e.from)) return null;
      loops.add(e.from);
    }
    out.push({ from: e.from, to: e.to, label: e.label, kind: e.kind as EdgeKind });
  }
  return out;
}

export function parseFlow(rawNodes: unknown, rawEdges: unknown): { nodes: FlowNode[]; edges: FlowEdge[] } | null {
  const nodes = flowNodes(rawNodes);
  const edges = nodes && flowEdges(rawEdges, new Set(nodes.map((n) => n.id)));
  return nodes && edges ? { nodes, edges } : null;
}
