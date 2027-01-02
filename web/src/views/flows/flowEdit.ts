// What editing a graph flow does to its definition (flow-canvas.md section 13). Pure. Which fields a node has comes from
// `node-kinds`; every field that is not touched is kept as it is, and the daemon is the only judge of the result.
import type { FlowDefinition, FlowEdge, FlowNode, KindInfo } from "./flowApi";
import { onOf, outcomesOf, words } from "./flowGraph";

export const NEW_FLOW_DESCRIPTION = "A new flow.";
const LOOP_ROUNDS = 3;

/** A new flow: a start and an end. */
export const smallestFlow = (name: string): FlowDefinition => ({
  name,
  description: NEW_FLOW_DESCRIPTION,
  nodes: [{ id: "start", kind: "start" }, { id: "end", kind: "end", result: "ok" }],
  edges: [{ from: "start", to: "end" }],
});

export interface Addable {
  id: string;
  label: string;
  why?: string;
}

export function addable(def: FlowDefinition, kinds: KindInfo[], maxNodes: number): Addable[] {
  const full = def.nodes.length >= maxNodes ? `A flow has at most ${maxNodes} nodes.` : undefined;
  const started = def.nodes.some((n) => n.kind === "start");
  return kinds.map((k) => ({ id: k.kind, label: words(k.kind), why: k.kind === "start" && started ? "A flow has exactly one start node." : full }));
}

export function freeId(def: FlowDefinition, base: string): string {
  const taken = new Set(def.nodes.map((n) => n.id));
  let id = base;
  for (let n = 2; taken.has(id); n++) id = `${base}-${n}`;
  return id;
}

/** A new node of a kind: only what its fields need to be there. */
export function newNode(def: FlowDefinition, info: KindInfo): FlowNode {
  const node: FlowNode = { id: freeId(def, info.kind.replace(/_/g, "-")), kind: info.kind };
  for (const f of info.fields) {
    if (!f.required || f.type === "id") continue;
    if (f.type === "choice") node[f.name] = f.values?.[0] ?? "";
    else if (f.type === "words") node[f.name] = (f.min ?? 0) > 0 ? ["Continue"] : [];
    else if (!["worker", "object", "number", "choices", "model"].includes(f.type)) node[f.name] = "";
  }
  return node;
}

export function addNode(def: FlowDefinition, info: KindInfo): { def: FlowDefinition; id: string } {
  const node = newNode(def, info);
  return { def: { ...def, nodes: [...def.nodes, node] }, id: node.id };
}

/** Whether a way of edges leads from `from` to `to`. */
function leads(def: FlowDefinition, from: string, to: string): boolean {
  const seen = new Set([from]);
  for (const at of seen) {
    if (at === to) return true;
    for (const e of def.edges) if (e.from === at) seen.add(e.to);
  }
  return false;
}

/** Why a wire cannot be drawn, or null. */
export function wireRule(def: FlowDefinition, source: string, target: string, on: string | undefined): string | null {
  if (!on) return "An end has no next node.";
  if (def.nodes.find((n) => n.id === target)?.kind === "start") return "Nothing leads back to the start.";
  return def.edges.some((e) => e.from === source && e.to === target && onOf(e) === on) ? `${source} goes to ${target} on ${on} already.` : null;
}

const edge = (from: string, to: string, on: string, max_rounds?: number): FlowEdge => ({ from, to, ...(on === "ok" ? {} : { on }), ...(max_rounds === undefined ? {} : { max_rounds }) });

/** One outcome has one edge: a new wire takes the place of the old one. A wire that closes a loop gets a limit. */
export function wire(def: FlowDefinition, source: string, target: string, on: string | undefined): FlowDefinition {
  if (!on || wireRule(def, source, target, on)) return def;
  const old = def.edges.findIndex((e) => e.from === source && onOf(e) === on);
  const rest = def.edges.filter((_, i) => i !== old);
  const closes = leads({ ...def, edges: rest }, target, source);
  const made = edge(source, target, on, closes ? (def.edges[old]?.max_rounds ?? LOOP_ROUNDS) : undefined);
  const edges = old < 0 ? [...def.edges, made] : def.edges.map((e, i) => (i === old ? made : e));
  return { ...def, edges };
}

export interface Removed {
  def: FlowDefinition;
  /** Why something of the selection stayed, or "". */
  refused: string;
}

/** Delete nodes and edges (by their place in `edges`). */
export function removeFlow(def: FlowDefinition, nodes: string[], edges: number[]): Removed {
  const start = def.nodes.find((n) => n.kind === "start")?.id;
  const gone = new Set(nodes.filter((n) => n !== start));
  return {
    def: {
      ...def,
      nodes: def.nodes.filter((n) => !gone.has(n.id)),
      edges: def.edges.filter((e, i) => !gone.has(e.from) && !gone.has(e.to) && !edges.includes(i)),
    },
    refused: start && nodes.includes(start) ? "A flow has exactly one start node: it cannot be deleted." : "",
  };
}

export function setRounds(def: FlowDefinition, index: number, rounds: number | undefined): FlowDefinition {
  return { ...def, edges: def.edges.map((e, i) => (i === index ? edge(e.from, e.to, onOf(e), rounds) : e)) };
}

/** Set one field of a node; `undefined` leaves it out. Edges follow an outcome that is renamed and go with one that is gone. */
export function setField(def: FlowDefinition, id: string, name: string, value: unknown, kinds: KindInfo[]): FlowDefinition {
  const old = def.nodes.find((n) => n.id === id);
  if (!old) return def;
  const next: FlowNode = { ...old, [name]: value };
  if (value === undefined) delete next[name];
  // The arguments of one tool are not another's; a model name of a coding agent and a model ref are not each other's.
  if (name === "tool" && value !== old.tool) delete next.args;
  if (name === "worker" && (value as { kind?: string } | undefined)?.kind !== (old.worker as { kind?: string } | undefined)?.kind) delete next.model;
  const nodes = def.nodes.map((n) => (n.id === id ? next : n));
  const before = outcomesOf(old, kinds);
  const after = outcomesOf(next, kinds);
  if (!Array.isArray(old.buttons) || JSON.stringify(before) === JSON.stringify(after)) return { ...def, nodes };
  const renamed = before.length === after.length;
  const edges = def.edges.flatMap((e) => {
    if (e.from !== id || after.includes(onOf(e))) return [e];
    const i = before.indexOf(onOf(e));
    return renamed && i >= 0 ? [edge(e.from, e.to, after[i], e.max_rounds)] : [];
  });
  return { ...def, nodes, edges };
}

const ID = /^[a-z0-9][a-z0-9-]{0,63}$/;

export function idProblem(def: FlowDefinition, old: string, id: string): string {
  if (!ID.test(id)) return "An id is lower case letters, digits and hyphens, at most 64.";
  return id !== old && def.nodes.some((n) => n.id === id) ? "This id is used already." : "";
}

/** Rename a node: the edges, the `node` fields and the references that name it follow. */
export function renameNode(def: FlowDefinition, old: string, id: string, kinds: KindInfo[]): FlowDefinition {
  if (old === id || idProblem(def, old, id)) return def;
  const ref = (text: string) => text.split(`nodes.${old}.`).join(`nodes.${id}.`);
  const nodes = def.nodes.map((n) => {
    const out: FlowNode = n.id === old ? { ...n, id } : { ...n };
    for (const f of kinds.find((k) => k.kind === n.kind)?.fields ?? []) {
      const v = out[f.name];
      if (typeof v !== "string") continue;
      if (f.type === "node" && v === old) out[f.name] = id;
      if (f.type === "template" || f.type === "reference") out[f.name] = ref(v);
    }
    return out;
  });
  const to = (n: string) => (n === old ? id : n);
  return { ...def, nodes, edges: def.edges.map((e) => ({ ...e, from: to(e.from), to: to(e.to) })) };
}
