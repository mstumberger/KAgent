// A run's plan as a flow (docs/specs/diagrams.md section 10.1): a pure function, no React. Titles and ids are a model's words:
// they are only ever text. Kinds and tones come from fixed tables.
import type { Flow, FlowEdge, FlowNode, NodeKind, NodeTone } from "../../components/diagram/flow/types";
import { taskWord } from "./model";
import type { Task, TaskState } from "./apiTypes";

export const MAX_NODES = 40;
export const MAX_EDGES = 60;
const LABEL_MAX = 60;

export const STATE_KIND: Record<TaskState, NodeKind> = {
  waiting: "wait", blocked: "wait", parked: "wait", implementing: "step", in_review: "step", changes: "step", joining: "step",
  needs_owner: "step", done: "ok", dropped: "step", failed: "fail", stopped: "step",
};
export const STATE_TONE: Partial<Record<TaskState, NodeTone>> = {
  implementing: "active", in_review: "active", changes: "active", joining: "active", needs_owner: "attention", dropped: "off", stopped: "off",
};

/** At most `max` characters (not UTF-16 units), the last an ellipsis when something was cut. */
export function cutLabel(text: string, max: number = LABEL_MAX): string {
  const all = [...text];
  return all.length <= max ? text : `${all.slice(0, max - 1).join("")}…`;
}

/** The flow of the tasks, or `null` when it is too large to draw. */
export function planFlow(tasks: Task[], title: string): Flow | null {
  const ids = new Set(tasks.map((t) => t.id));
  if (ids.size > MAX_NODES) return null;
  const nodes: FlowNode[] = [];
  const edges: FlowEdge[] = [];
  const seen = new Set<string>();
  for (const t of tasks) {
    if (seen.has(t.id)) continue;
    seen.add(t.id);
    const tone = STATE_TONE[t.state];
    nodes.push({
      id: t.id,
      label: cutLabel(`${t.id} ${t.title}`.trim()),
      sub: `${taskWord(t.state)}${t.round > 1 ? `, round ${t.round}` : ""}`,
      kind: STATE_KIND[t.state] ?? "step",
      ...(tone ? { tone } : {}),
    });
    for (const from of new Set(t.dependsOn)) {
      if (from !== t.id && ids.has(from)) edges.push({ from, to: t.id, kind: "normal" });
    }
  }
  return edges.length > MAX_EDGES ? null : { title, evidence: "measured", type: "flow", nodes, edges };
}
