// The findings of a flow (flow-canvas.md section 13): which node a sentence of the daemon names, and what a form can say about its
// own fields before the daemon does. The daemon decides.
import type { FieldInfo, FlowDefinition, FlowNode } from "./flowApi";

/** The node a finding names ("node `x`: ...", "edge `a` -> `b`: ...", "the loop `a` -> ...", "node 3: ..."), or "". */
export function nodeOfFinding(sentence: string, def: FlowDefinition): string {
  const has = (id: string | undefined) => (id !== undefined && def.nodes.some((n) => n.id === id) ? id : "");
  const named = /^(?:node|edge|the loop) `([^`]+)`/.exec(sentence) ?? /^node \d+ \(`([^`]+)`\)/.exec(sentence);
  if (named) return has(named[1]);
  const nth = /^node (\d+):/.exec(sentence);
  if (nth) return has(def.nodes[Number(nth[1]) - 1]?.id);
  const edge = /^edge (\d+):/.exec(sentence);
  return edge ? has(def.edges[Number(edge[1]) - 1]?.from) : "";
}

const chars = (text: string) => [...text].length;

/** What breaks `required`, `min` or `max` of a field, or "". */
export function fieldProblem(field: FieldInfo, node: FlowNode): string {
  const v = node[field.name];
  const missing = v === undefined || v === "" || (Array.isArray(v) && v.length === 0);
  if (missing) return field.required ? "Required." : "";
  const size = typeof v === "number" ? v : typeof v === "string" ? chars(v) : Array.isArray(v) ? v.length : field.type === "object" ? new TextEncoder().encode(JSON.stringify(v)).length : null;
  if (size === null) return "";
  const what = typeof v === "number" ? "" : Array.isArray(v) ? " entries" : field.type === "object" ? " bytes" : " characters";
  if (field.max !== undefined && size > field.max) return `At most ${field.max}${what}.`;
  return field.min !== undefined && size < field.min ? `At least ${field.min}${what}.` : "";
}

/** "Required, 1 to 8000." */
export function fieldRule(field: FieldInfo): string {
  const range = field.max === undefined ? "" : `${field.min ?? 0} to ${field.max}`;
  return [field.required ? "Required" : "Optional", range].filter(Boolean).join(", ");
}
