// A workflow definition as a picture (docs/specs/flow-canvas.md section 4): a pure function, no React. The words of a definition
// are only ever text.
import type { Flow, FlowEdge, FlowNode } from "../../components/diagram/flow/types";
import type { Definition, Step } from "../../settings/workflows/api";

/** What a node stands for: a step (its place in `steps`), or one of the marks the picture adds. */
export type NodeRef = { step: number } | { mark: "start" | "gate" | "end" };
export type Picture = { flow: Flow; refs: Record<string, NodeRef> } | { error: string };

const DO_WORD: Record<string, string> = { summary: "summary", push: "push", pull_request: "pull request" };

const isStep = (s: unknown): s is Step =>
  typeof s === "object" && s !== null && typeof (s as Step).id === "string" && (s as Step).id !== "" && typeof (s as Step).role === "string";

function workerWord(s: Step): string {
  if (s.worker) return `${s.worker.kind} ${s.worker.profile}`;
  return s.for_each ? "a team member" : "no worker";
}

function stepNode(id: string, s: Step): FlowNode {
  const each = s.for_each ? `for each task${s.parallel ? `, parallel ${s.parallel}` : ""}` : "";
  const named = `${s.id} (${s.role})`;
  if (s.do) return { id, label: DO_WORD[s.do] ?? s.do, sub: named, kind: "service" };
  return { id, label: named, sub: [workerWord(s), s.model ? `model ${s.model}` : "", each].filter(Boolean).join(" · "), kind: "step" };
}

const rounds = (n: number) => `changes, at most ${n} ${n === 1 ? "round" : "rounds"}`;

export function definitionToFlow(definition: Definition): Picture {
  const steps: unknown = definition?.steps;
  if (!Array.isArray(steps) || steps.length === 0) return { error: "The definition has no steps." };
  if (!steps.every(isStep)) return { error: "A step of the definition has no id or no role." };
  const node = new Map<string, string>();
  for (const s of steps) {
    if (node.has(s.id)) return { error: `Two steps have the id '${s.id}'.` };
    node.set(s.id, `step:${s.id}`);
  }
  const nodes: FlowNode[] = [{ id: "start", label: "start", kind: "start" }];
  const edges: FlowEdge[] = [];
  const refs: Record<string, NodeRef> = { start: { mark: "start" } };
  let last = "start";
  const add = (n: FlowNode, ref: NodeRef) => {
    nodes.push(n);
    refs[n.id] = ref;
    edges.push({ from: last, to: n.id, kind: "normal" });
    last = n.id;
  };
  for (let i = 0; i < steps.length; i++) {
    const s = steps[i];
    const id = node.get(s.id)!;
    add(stepNode(id, s), { step: i });
    if (s.on_changes) {
      const to = node.get(s.on_changes.back_to);
      if (!to) return { error: `Step '${s.id}' sends changes back to '${s.on_changes.back_to}', which is not a step.` };
      edges.push({ from: id, to, label: rounds(s.on_changes.max_rounds), kind: "back" });
    }
    if (s.gate === "owner") add({ id: `gate:${s.id}`, label: "You approve the plan", kind: "wait" }, { mark: "gate" });
  }
  add({ id: "end", label: "end", kind: "ok" }, { mark: "end" });
  return { flow: { title: definition.name, evidence: "from_source", type: "flow", nodes, edges }, refs };
}
