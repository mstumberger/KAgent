// What the owner may draw on a flow of an answer (diagrams.md section 13.3): the limits of the schema hold while editing, and what
// would be refused is not drawn, with the reason. Pure.
import type { EdgeKind, FlowEdge, FlowNode, NodeKind } from "../flow/types";
import type { Drawn } from "./diff";

export const MAX_NODES = 40;
export const MAX_EDGES = 60;
export const MAX_GROUPS = 8;
export const NODE_KINDS: readonly NodeKind[] = ["step", "start", "decision", "service", "store", "external", "wait", "ok", "fail"];
export const EDGE_KINDS: readonly EdgeKind[] = ["normal", "async", "back", "fail"];
export const NEW_LABEL = "New box";

export const TOO_MANY_NODES = `A diagram holds at most ${MAX_NODES} boxes.`;
export const TOO_MANY_EDGES = `A diagram holds at most ${MAX_EDGES} wires.`;

/** A control character, a line separator or a text-direction override, as the daemon reads them. */
const hostile = (value: string) =>
  [...value].some((ch) => {
    const c = ch.codePointAt(0)!;
    return c < 0x20 || (c >= 0x7f && c <= 0x9f) || (c >= 0x2028 && c <= 0x202e) || (c >= 0x2066 && c <= 0x2069);
  });

/** Why a typed text cannot be used, or "". `optional`: empty means none. */
export function textRefusal(what: string, value: string, max: number, optional: boolean): string {
  if (hostile(value)) return `${what}: no control characters or text-direction overrides.`;
  if (value.trim() === "") return optional ? "" : `${what}: 1 to ${max} characters.`;
  const n = [...value].length;
  return n > max ? `${what}: ${n} characters, at most ${max}.` : "";
}

const selfLoop = (d: Drawn, id: string) => d.edges.some((e) => e.from === id && e.to === id);

/** Why a wire from `source` to `target` cannot be drawn, or null. */
export function wireRefusal(d: Drawn, source: string, target: string): string | null {
  if (d.edges.length >= MAX_EDGES) return TOO_MANY_EDGES;
  return source === target && selfLoop(d, source) ? "A box has at most one wire to itself." : null;
}

export function addWire(d: Drawn, source: string, target: string): Drawn {
  return wireRefusal(d, source, target) ? d : { nodes: d.nodes, edges: [...d.edges, { from: source, to: target, kind: "normal" }] };
}

/** An id that neither the original nor the edited diagram uses, so that a new box is never read as a renamed one. */
export function newId(original: Drawn, now: Drawn): string {
  const used = new Set([...original.nodes, ...now.nodes].map((n) => n.id));
  let i = 1;
  while (used.has(`n${i}`)) i++;
  return `n${i}`;
}

export function addNode(original: Drawn, d: Drawn): { d: Drawn; id: string } | null {
  if (d.nodes.length >= MAX_NODES) return null;
  const id = newId(original, d);
  return { d: { nodes: [...d.nodes, { id, label: NEW_LABEL, kind: "step" }], edges: d.edges }, id };
}

/** Delete boxes (with their wires) and wires (by their place in the list). The last box stays. */
export function remove(d: Drawn, nodes: string[], wires: number[]): { d: Drawn; refused: string } {
  const gone = new Set(nodes);
  let kept = d.nodes.filter((n) => !gone.has(n.id));
  let refused = "";
  if (kept.length === 0) {
    kept = d.nodes.slice(0, 1);
    gone.delete(kept[0].id);
    refused = "A diagram has at least one box.";
  }
  const edges = d.edges.filter((e, i) => !wires.includes(i) && !gone.has(e.from) && !gone.has(e.to));
  return { d: { nodes: kept, edges }, refused };
}

const groupsOf = (nodes: FlowNode[]) => new Set(nodes.flatMap((n) => (n.group === undefined ? [] : [n.group])));

/** A box with another label, kind or group (an empty group: none), or why not. */
export function changeNode(d: Drawn, id: string, patch: { label?: string; kind?: NodeKind; group?: string }): { d: Drawn; refused: string } {
  const refused =
    (patch.label !== undefined && textRefusal("Label", patch.label, 60, false)) || (patch.group !== undefined && textRefusal("Group", patch.group, 40, true)) || "";
  if (refused) return { d, refused };
  const nodes = d.nodes.map((n) => {
    if (n.id !== id) return n;
    const next: FlowNode = { ...n, ...patch };
    if (patch.group !== undefined && patch.group.trim() === "") delete next.group;
    return next;
  });
  if (groupsOf(nodes).size > MAX_GROUPS) return { d, refused: `A diagram has at most ${MAX_GROUPS} groups.` };
  return { d: { nodes, edges: d.edges }, refused: "" };
}

/** A wire with another label (empty: none) or kind, or why not. */
export function changeWire(d: Drawn, index: number, patch: { label?: string; kind?: EdgeKind }): { d: Drawn; refused: string } {
  const refused = (patch.label !== undefined && textRefusal("Label", patch.label, 60, true)) || "";
  if (refused) return { d, refused };
  const edges = d.edges.map((e, i) => {
    if (i !== index) return e;
    const next: FlowEdge = { ...e, ...patch };
    if (patch.label !== undefined && patch.label.trim() === "") delete next.label;
    return next;
  });
  return { d: { nodes: d.nodes, edges }, refused: "" };
}
