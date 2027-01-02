// What drawing on the Map means (flow-canvas.md section 12). Pure: which wire is refused, and what a deletion takes away.
import type { Row } from "../../settings/workflows/api";
import type { Trigger } from "../../settings/workflows/triggersApi";
import type { WireRef } from "./mapToFlow";

export const NEW_SCHEDULE = "new:schedule";
export const NEW_GITHUB = "new:github";

export interface MapData {
  rows: Row[];
  triggers: Trigger[];
}

const workflowOf = (data: MapData, node: string) => data.rows.find((r) => `w:${r.name}` === node);

/** The loop through two or more workflows that a run trigger "a run of `from` ended, start `to`" would close, whatever folder it is
 * given; null when none is certain. A workflow that starts itself again is a retry, bounded by the chain limit.
 * The daemon's rule (triggers.md section 2, rule 10) knows the folders and has the last word. */
export function loopOf(triggers: Trigger[], from: string, to: string): string[] | null {
  if (from === to) return null;
  const runs = triggers.flatMap((t) => (t.source.type === "run" ? [{ ...t, source: t.source }] : []));
  const seen = new Set<string>();
  const walk = (ended: string, folder: string | null, path: string[]): string[] | null => {
    for (const t of runs) {
      // The first step's folder is the new trigger's, not yet chosen: only a trigger that watches any folder is certain.
      if (seen.has(t.id) || !t.source.workflows.includes(ended) || (t.source.project !== null && t.source.project !== folder)) continue;
      seen.add(t.id);
      const next = [...path, t.workflow];
      if (t.workflow === from) return next.filter((w, i) => w !== next[i - 1]);
      const found = walk(t.workflow, t.project, next);
      if (found) return found;
    }
    return null;
  };
  return walk(to, null, [from, to]);
}

/** Why a wire from node `source` to node `target` cannot be drawn, or null. */
export function mapRule(data: MapData, source: string, target: string): string | null {
  const to = workflowOf(data, target);
  if (!to) return "A wire goes into a workflow.";
  if (source === NEW_SCHEDULE) return to.schedule ? `${to.name} has a schedule already: select it to change it.` : null;
  if (source === NEW_GITHUB) return null;
  const from = workflowOf(data, source);
  if (!from) return "A wire starts at a workflow, or at a box added from the list.";
  const loop = loopOf(data.triggers, from.name, to.name);
  return loop ? `This makes a loop of runs that start each other (${loop.join(" -> ")}).` : null;
}

export type Removal = { kind: "schedule"; workflow: string } | { kind: "trigger"; id: string } | { kind: "source"; id: string; from: string };

/** What deleting these boxes and wires takes away, and why something of it stays. */
export function removals(data: MapData, nodes: string[], wires: WireRef[]): { list: Removal[]; refused: string } {
  const list: Removal[] = [];
  let refused = "";
  const add = (r: Removal) => {
    if (!list.some((o) => JSON.stringify(o) === JSON.stringify(r))) list.push(r);
  };
  for (const n of nodes) {
    if (n.startsWith("sch:")) add({ kind: "schedule", workflow: n.slice(4) });
    else if (n.startsWith("trg:")) add({ kind: "trigger", id: n.slice(4) });
    else if (n.startsWith("w:")) refused = "A workflow is deleted in Settings, not here.";
    else if (n === "any") refused = "Delete the wire of a trigger that watches any run, not this box.";
  }
  for (const w of wires) {
    if (w.type === "schedule") add({ kind: "schedule", workflow: w.workflow });
    else
      for (const id of w.ids) {
        const t = data.triggers.find((x) => x.id === id);
        const several = w.from !== null && t?.source.type === "run" && t.source.workflows.length > 1;
        add(several ? { kind: "source", id, from: w.from! } : { kind: "trigger", id });
      }
  }
  return { list, refused };
}

const named = (data: MapData, id: string) => data.triggers.find((t) => t.id === id)?.name ?? id;

export function describe(data: MapData, list: Removal[]): string {
  return list
    .map((r) =>
      r.kind === "schedule" ? `The schedule of ${r.workflow} is removed.` : r.kind === "trigger" ? `The trigger ${named(data, r.id)} is deleted, with its receipts and the list of its events.` : `The trigger ${named(data, r.id)} no longer watches ${r.from}; it goes on watching the others.`,
    )
    .join(" ");
}

/** A name for a new trigger: the rule of workflow names, not taken. */
export function triggerName(triggers: Trigger[], from: string, to: string): string {
  const base = `${from}-then-${to}`.slice(0, 60).replace(/-+$/, "");
  let name = base;
  for (let n = 2; triggers.some((t) => t.name === name); n++) name = `${base}-${n}`;
  return name;
}
