// The difference between a flow and the owner's edit of it (diagrams.md section 13.5). The daemon has the same rules
// (`crates/kagent-core/src/diagram/diff.rs`); both are tested against `scripts/fixtures/diagram-diff.json`. Pure.
import type { FlowEdge, FlowNode } from "../flow/types";

export interface Change {
  text: string;
  /** The wires that went with a removed box. */
  under: string[];
}

export interface Drawn { nodes: FlowNode[]; edges: FlowEdge[] }

const quote = (text: string) => JSON.stringify(text);
const optional = (text: string | undefined) => (text === undefined ? "none" : quote(text));
const change = (text: string): Change => ({ text, under: [] });

/** How the boxes of one drawing are named: the label, and the id where another box has the same label. */
function names(nodes: FlowNode[]) {
  const used = new Map<string, number>();
  for (const n of nodes) used.set(n.label, (used.get(n.label) ?? 0) + 1);
  const said = new Map(nodes.map((n) => [n.id, used.get(n.label)! > 1 ? `${quote(n.label)} [${n.id}]` : quote(n.label)]));
  const node = (id: string) => said.get(id) ?? quote(id);
  const ends = (e: FlowEdge) => `${node(e.from)} -> ${node(e.to)}${e.kind === "normal" ? "" : ` (${e.kind})`}`;
  const wire = (e: FlowEdge) => `${ends(e)}${e.label === undefined ? "" : ` labelled ${quote(e.label)}`}`;
  return { node, ends, wire };
}

/** What changed in a box that is in both. */
function changedFields(a: FlowNode, b: FlowNode): string[] {
  const out: string[] = [];
  if (a.kind !== b.kind) out.push(`kind ${a.kind} -> ${b.kind}`);
  if (a.sub !== b.sub) out.push(`sub ${optional(a.sub)} -> ${optional(b.sub)}`);
  if (a.group !== b.group) out.push(`group ${optional(a.group)} -> ${optional(b.group)}`);
  return out;
}

/** What is not the default of an added box, in brackets; empty for a plain step. */
function extras(n: FlowNode): string {
  const out: string[] = [];
  if (n.kind !== "step") out.push(`kind ${n.kind}`);
  if (n.group !== undefined) out.push(`group ${quote(n.group)}`);
  if (n.sub !== undefined) out.push(`sub ${quote(n.sub)}`);
  return out.length ? ` (${out.join(", ")})` : "";
}

const sameEnds = (a: FlowEdge, b: FlowEdge) => a.from === b.from && a.to === b.to && a.kind === b.kind;

/** The changes that turn `before` into `after`, in the order of section 13.5. Empty: nothing changed. */
export function diagramDiff(before: Drawn, after: Drawn): Change[] {
  const was = names(before.nodes);
  const is = names(after.nodes);
  const oldNodes = new Map(before.nodes.map((n) => [n.id, n]));
  const kept = new Set(after.nodes.map((n) => n.id));
  // A wire that is the same in both, or gone with its box, is done.
  const oldDone = before.edges.map(() => false);
  const newDone = after.edges.map(() => false);
  const out: Change[] = [];

  for (const n of before.nodes) {
    if (kept.has(n.id)) continue;
    const under: string[] = [];
    before.edges.forEach((e, i) => {
      if (oldDone[i] || (e.from !== n.id && e.to !== n.id)) return;
      oldDone[i] = true;
      under.push(`wire ${was.wire(e)}`);
    });
    const count = under.length === 0 ? "" : under.length === 1 ? " (and its 1 wire)" : ` (and its ${under.length} wires)`;
    out.push({ text: `removed node ${was.node(n.id)}${count}`, under });
  }
  for (const n of after.nodes) {
    const old = oldNodes.get(n.id);
    if (!old) continue;
    if (old.label !== n.label) out.push(change(`renamed node ${was.node(n.id)} to ${is.node(n.id)}`));
    const fields = changedFields(old, n);
    if (fields.length) out.push(change(`changed node ${is.node(n.id)}: ${fields.join(", ")}`));
  }
  for (const n of after.nodes) {
    if (!oldNodes.has(n.id)) out.push(change(`added node ${is.node(n.id)}${extras(n)}`));
  }

  // Wires are the same by their ends and kind: first those with the same label, then the rest in order.
  after.edges.forEach((b, j) => {
    const i = before.edges.findIndex((a, k) => !oldDone[k] && sameEnds(a, b) && a.label === b.label);
    if (i < 0) return;
    oldDone[i] = true;
    newDone[j] = true;
  });
  const relabelled: Change[] = [];
  after.edges.forEach((b, j) => {
    if (newDone[j]) return;
    const i = before.edges.findIndex((a, k) => !oldDone[k] && sameEnds(a, b));
    if (i < 0) return;
    oldDone[i] = true;
    newDone[j] = true;
    relabelled.push(change(`changed wire ${is.ends(b)}: label ${optional(before.edges[i].label)} -> ${optional(b.label)}`));
  });
  out.push(...before.edges.filter((_, i) => !oldDone[i]).map((e) => change(`removed wire ${was.wire(e)}`)));
  out.push(...relabelled);
  out.push(...after.edges.filter((_, i) => !newDone[i]).map((e) => change(`added wire ${is.wire(e)}`)));
  return out;
}
