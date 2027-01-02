// The Map (docs/specs/flow-canvas.md section 5): the workflows and everything that starts them, as a picture. A pure function, no
// React. Names, times and repositories are only ever text.
import type { Flow, FlowEdge, FlowNode } from "../../components/diagram/flow/types";
import type { Row, Schedule } from "../../settings/workflows/api";
import type { Outcome, PrEvent, Trigger } from "../../settings/workflows/triggersApi";

export interface Scheduled { workflow: string; schedule: Schedule }
/** `workflows`: the node ids that stand for a workflow of the list, and its name (a double click opens it). */
/** What a wire of the Map stands for: a schedule, or triggers (several only as the one arrow of a workflow to itself). `from`: the
 * source workflow of a run trigger that names it. */
export type WireRef = { type: "schedule"; workflow: string } | { type: "trigger"; ids: string[]; from: string | null };
/** `wires[i]` is what `flow.edges[i]` stands for. */
export interface MapPicture { flow: Flow; workflows: Record<string, string>; wires: WireRef[] }

const OUTCOME: Record<Outcome, string> = { done: "ok", failed: "failed", stopped: "stopped" };
const EVENT: Record<PrEvent, string> = { pr_opened: "opened", pr_updated: "updated", checks_failed: "checks failed", review_submitted: "review" };

const either = (words: string[]) => (words.length > 1 ? `${words.slice(0, -1).join(", ")} or ${words[words.length - 1]}` : (words[0] ?? ""));
const off = (enabled: boolean) => (enabled ? "" : ", off");
const muted = (enabled: boolean): Pick<FlowNode, "tone"> => (enabled ? {} : { tone: "off" });

/** A node is 20 characters wide: a longer name breaks after a hyphen, not in the middle of a word. */
function broken(name: string): string {
  const cut = name.length > 20 ? name.lastIndexOf("-", 19) : -1;
  return cut < 0 ? name : `${name.slice(0, cut + 1)} ${name.slice(cut + 1)}`;
}

export const schedulesOf = (rows: Row[]): Scheduled[] => rows.flatMap((r) => (r.schedule ? [{ workflow: r.name, schedule: r.schedule }] : []));

export function mapToFlow(rows: Row[], schedules: Scheduled[], triggers: Trigger[]): MapPicture {
  const nodes: FlowNode[] = [];
  const edges: FlowEdge[] = [];
  const workflows: Record<string, string> = {};
  const have = new Set<string>();
  const add = (n: FlowNode) => {
    if (have.has(n.id)) return n.id;
    have.add(n.id);
    nodes.push(n);
    return n.id;
  };
  for (const r of rows) workflows[add({ id: `w:${r.name}`, label: broken(r.name), sub: r.shipped ? "shipped" : "yours", kind: "step" })] = r.name;
  /** The node of a workflow a trigger or schedule names; one that is not in the list is shown as such. */
  const workflow = (name: string) => (have.has(`w:${name}`) ? `w:${name}` : add({ id: `w:${name}`, label: broken(name), sub: "not usable", kind: "fail" }));
  const wires: WireRef[] = [];
  const loops = new Map<string, { edge: FlowEdge; ref: WireRef }>();
  const wire = (from: string, to: string, label: string | undefined, ref: WireRef) => {
    const e: FlowEdge = { from, to, kind: "normal", ...(label ? { label } : {}) };
    const add1 = () => {
      edges.push(e);
      wires.push(ref);
    };
    if (from !== to) return add1();
    // The layout holds one loop a node, so several triggers back to the same workflow are one arrow.
    const old = loops.get(from);
    if (old) {
      old.edge.label = [old.edge.label, label].filter(Boolean).join("; ");
      if (old.ref.type === "trigger" && ref.type === "trigger") old.ref.ids.push(...ref.ids);
    } else {
      loops.set(from, { edge: e, ref });
      add1();
    }
  };
  for (const { workflow: name, schedule } of schedules) {
    const to = workflow(name);
    const id = add({ id: `sch:${name}`, label: "Schedule", sub: `${schedule.scheduleText}${off(schedule.enabled)}`, kind: "start", ...muted(schedule.enabled) });
    wire(id, to, undefined, { type: "schedule", workflow: name });
  }
  for (const t of triggers) {
    const to = workflow(t.workflow);
    if (t.source.type === "run") {
      const label = `on ${either(t.source.outcomes.map((o) => OUTCOME[o]))}${off(t.enabled)}`;
      if (t.source.workflows.length === 0) wire(add({ id: "any", label: "Any run", kind: "external" }), to, label, { type: "trigger", ids: [t.id], from: null });
      else for (const from of t.source.workflows) wire(workflow(from), to, label, { type: "trigger", ids: [t.id], from });
    } else {
      const id = add({ id: `trg:${t.id}`, label: "GitHub pull request", sub: t.source.repositories.join(", "), kind: "external", ...muted(t.enabled) });
      wire(id, to, `on ${t.source.events.map((e) => EVENT[e]).join(", ")}${off(t.enabled)}`, { type: "trigger", ids: [t.id], from: null });
    }
  }
  return { flow: { title: "Map of workflows", evidence: "from_source", type: "flow", nodes, edges }, workflows, wires };
}
