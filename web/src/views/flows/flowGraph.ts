// A graph flow as a picture (flow-canvas.md section 13): a pure function from the definition to the nodes and edges the layout and
// the canvas take. The words of a definition are only ever text.
import type { Flow, FlowEdge as Line, FlowNode as Box, NodeKind } from "../../components/diagram/flow/types";
import type { FlowDefinition, FlowEdge, FlowNode, KindInfo } from "./flowApi";

/** What a wire of the picture stands for: edges of the definition (by their place; several only as the one loop of a node), or the
 * `node` field of a for_each. */
export type EdgeRef = { edges: number[] } | { each: string };

export interface FlowPicture {
  flow: Flow;
  /** The outcomes a wire can be drawn from, by node. */
  ports: Record<string, string[]>;
  /** `refs[i]` is what `flow.edges[i]` stands for, and `from[i]` the outcome it leaves on. */
  refs: EdgeRef[];
  from: (string | undefined)[];
}

export const onOf = (e: FlowEdge) => e.on ?? "ok";
export const words = (kind: string) => kind.replace(/_/g, " ").replace(/^./, (c) => c.toUpperCase());

/** The outcomes of a node: its buttons, else those of its kind. */
export function outcomesOf(node: FlowNode, kinds: KindInfo[]): string[] {
  if (Array.isArray(node.buttons)) return [...new Set(node.buttons.filter((b): b is string => typeof b === "string" && b !== ""))];
  return kinds.find((k) => k.kind === node.kind)?.outcomes ?? [];
}

const SHAPE: Record<string, NodeKind> = { start: "start", decision: "decision", wait_owner: "wait", workflow: "service", skill: "service", tool: "service", notify: "external", conversation: "external" };

const shapeOf = (n: FlowNode): NodeKind => (n.kind === "end" ? (n.result === "failed" ? "fail" : "ok") : (SHAPE[n.kind] ?? "step"));

/** The kind in words, and what the node names: a profile, a workflow, a skill or a tool. */
function detail(n: FlowNode): string {
  const worker = n.worker as { profile?: unknown } | undefined;
  const named = [n.skill, n.workflow, n.tool, worker?.profile, n.kind === "end" ? n.result : undefined].find((v) => typeof v === "string" && v !== "");
  const short = typeof named === "string" ? (named.length > 30 ? `${named.slice(0, 29)}…` : named) : "";
  return [words(n.kind), short].filter(Boolean).join(" · ");
}

const rounds = (e: FlowEdge) => (e.max_rounds === undefined ? onOf(e) : `${onOf(e)}, at most ${e.max_rounds} ${e.max_rounds === 1 ? "round" : "rounds"}`);

export function flowPicture(def: FlowDefinition, kinds: KindInfo[]): FlowPicture | { error: string } {
  if (!Array.isArray(def?.nodes) || def.nodes.length === 0 || !Array.isArray(def.edges)) return { error: "The definition has no nodes." };
  const ids = new Set<string>();
  for (const n of def.nodes) {
    if (typeof n?.id !== "string" || n.id === "" || typeof n.kind !== "string") return { error: "A node of the definition has no id or no kind." };
    if (ids.has(n.id)) return { error: `Two nodes have the id '${n.id}'.` };
    ids.add(n.id);
  }
  const lost = def.edges.find((e) => !ids.has(e.from) || !ids.has(e.to));
  if (lost) return { error: `The edge '${lost.from}' -> '${lost.to}' names a node that does not exist.` };
  const nodes: Box[] = def.nodes.map((n) => ({ id: n.id, label: n.id, sub: detail(n), kind: shapeOf(n) }));
  const ports: Record<string, string[]> = {};
  for (const n of def.nodes) ports[n.id] = [...new Set([...outcomesOf(n, kinds), ...def.edges.filter((e) => e.from === n.id).map(onOf)])];
  const lines: Line[] = [];
  const refs: EdgeRef[] = [];
  const from: (string | undefined)[] = [];
  const loops = new Map<string, number>();
  def.edges.forEach((e, i) => {
    const loop = e.from === e.to ? loops.get(e.from) : undefined;
    if (loop !== undefined) {
      (refs[loop] as { edges: number[] }).edges.push(i);
      lines[loop] = { ...lines[loop], label: `${lines[loop].label}; ${rounds(e)}` };
      return;
    }
    if (e.from === e.to) loops.set(e.from, lines.length);
    lines.push({ from: e.from, to: e.to, label: rounds(e), kind: e.max_rounds !== undefined ? "back" : onOf(e) === "failed" ? "fail" : "normal" });
    refs.push({ edges: [i] });
    from.push(onOf(e));
  });
  for (const n of def.nodes) {
    if (n.kind !== "for_each" || typeof n.node !== "string" || !ids.has(n.node) || n.node === n.id) continue;
    lines.push({ from: n.id, to: n.node, label: "for each item", kind: "async" });
    refs.push({ each: n.id });
    from.push(undefined);
  }
  return { flow: { title: def.name, evidence: "from_source", type: "flow", nodes, edges: lines }, ports, refs, from };
}
