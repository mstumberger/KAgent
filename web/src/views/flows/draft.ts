// What drawing on a workflow's picture does to its definition (flow-canvas.md section 11). Pure. Only these changes exist; every other
// field is kept as it is, and the daemon's validator is the only judge of the result.
import { freeRoles, insertAt, newStep, renamed, type Definition, type Role, type Step } from "../../settings/workflows/api";

export const MAX_STEPS = 8;
export const NEW_DESCRIPTION = "A new workflow.";

/** The smallest definition the validator accepts. */
export const smallest = (name: string): Definition => ({ name, description: NEW_DESCRIPTION, steps: [{ id: "wrap", role: "orchestrator", do: "summary" }] });

export const FIXED_WIRE = "This wire is fixed by the order of the steps. Only the wire from the reviewer back to the implementer, and your approval after the plan, can be drawn or deleted.";

const withSteps = (def: Definition, steps: Step[]): Definition => ({ ...def, steps });
const at = (def: Definition, node: string) => (node.startsWith("step:") ? def.steps.findIndex((s) => `step:${s.id}` === node) : -1);
const gateOf = (def: Definition, node: string) => def.steps.findIndex((s) => `gate:${s.id}` === node);

/** Why a wire from node `source` to node `target` cannot be drawn, or null. */
export function wireRule(def: Definition, source: string, target: string): string | null {
  const from = def.steps[at(def, source)];
  const to = def.steps[at(def, target)];
  if (from?.role !== "reviewer" || to?.role !== "implementer") return FIXED_WIRE;
  return from.on_changes ? `${from.id} already sends changes back to ${from.on_changes.back_to}: delete that wire first.` : null;
}

export function wire(def: Definition, source: string, target: string): Definition {
  if (wireRule(def, source, target)) return def;
  const i = at(def, source);
  const back = def.steps[at(def, target)].id;
  return withSteps(def, def.steps.map((s, j) => (j === i ? { ...s, on_changes: { back_to: back, max_rounds: 3, then: "owner" as const } } : s)));
}

const without = (def: Definition, i: number): Definition => {
  const gone = def.steps[i].id;
  return withSteps(def, def.steps.filter((_, j) => j !== i).map((s) => (s.on_changes?.back_to === gone ? { ...s, on_changes: null } : s)));
};
const patched = (def: Definition, i: number, patch: Partial<Step>): Definition => withSteps(def, def.steps.map((s, j) => (j === i ? { ...s, ...patch } : s)));

export interface Removed {
  def: Definition;
  /** Why something of the selection stayed, or "". */
  refused: string;
}

/** Delete the selected boxes and wires: what each means, and what cannot be deleted. */
export function remove(def: Definition, nodes: string[], wires: { source: string; target: string }[]): Removed {
  let next = def;
  let refused = "";
  for (const { source, target } of wires) {
    const from = next.steps[at(next, source)];
    const gate = gateOf(next, source) >= 0 ? gateOf(next, source) : gateOf(next, target);
    if (from?.on_changes && `step:${from.on_changes.back_to}` === target) next = patched(next, at(next, source), { on_changes: null });
    else if (gate >= 0) next = patched(next, gate, { gate: null });
    else refused = FIXED_WIRE;
  }
  for (const node of nodes) {
    if (gateOf(next, node) >= 0) next = patched(next, gateOf(next, node), { gate: null });
    else if (at(next, node) >= 0) {
      if (next.steps.length === 1) refused = "A workflow has at least one step.";
      else next = without(next, at(next, node));
    } else if (node === "start" || node === "end") refused = "The start and the end of a run cannot be deleted.";
  }
  return { def: next, refused };
}

type Do = NonNullable<Step["do"]>;
const DOES: Do[] = ["push", "pull_request", "summary"];
const DO_LABEL: Record<Do, string> = { summary: "Summary", push: "Push", pull_request: "Pull request" };
const ROLE_LABEL: Record<Role, string> = { planner: "Planner", implementer: "Implementer", reviewer: "Reviewer", orchestrator: "Orchestrator" };

export interface Addable {
  id: string;
  label: string;
  why?: string;
}

/** What can still be added: the roles that are not used, the orchestrator's `do` steps that are not, and the gate. */
export function addable(def: Definition): Addable[] {
  const full = def.steps.length >= MAX_STEPS ? `A workflow has at most ${MAX_STEPS} steps.` : undefined;
  const roles = freeRoles(def.steps).filter((r) => r !== "orchestrator").map((r) => ({ id: `role:${r}`, label: ROLE_LABEL[r], why: full }));
  const does = DOES.filter((d) => !def.steps.some((s) => s.do === d)).map((d) => ({ id: `do:${d}`, label: DO_LABEL[d], why: full }));
  const gate = def.steps.some((s) => s.role === "planner" && s.gate !== "owner") ? [{ id: "gate", label: "Your approval" }] : [];
  return [...roles, ...does, ...gate];
}

/** The definition with the palette's `item` added at the place the engine's order gives it. */
export function add(def: Definition, item: string): Definition {
  const found = addable(def).find((a) => a.id === item);
  if (!found || found.why) return def;
  if (item === "gate") return patched(def, def.steps.findIndex((s) => s.role === "planner"), { gate: "owner" });
  const [kind, word] = item.split(":");
  const steps = [...def.steps];
  if (kind === "role") {
    steps.splice(insertAt(steps, word as Role), 0, newStep(word as Role, steps));
  } else {
    const d = word as Do;
    const base = d.replace("_", "-");
    let id = base;
    for (let n = 2; steps.some((s) => s.id === id); n++) id = `${base}-${n}`;
    const later = steps.findIndex((s) => s.role === "orchestrator" && DOES.indexOf(s.do ?? "summary") > DOES.indexOf(d));
    steps.splice(later < 0 ? steps.length : later, 0, { id, role: "orchestrator", do: d });
  }
  return withSteps(def, steps);
}

export const setStep = (def: Definition, i: number, step: Step): Definition => withSteps(def, renamed(def.steps, i, step));
export const removeStep = (def: Definition, i: number): Definition => (def.steps.length > 1 ? without(def, i) : def);

export function setRounds(def: Definition, i: number, rounds: number): Definition {
  const o = def.steps[i]?.on_changes;
  return o && Number.isInteger(rounds) && rounds >= 1 && rounds <= 5 ? patched(def, i, { on_changes: { ...o, max_rounds: rounds } }) : def;
}
