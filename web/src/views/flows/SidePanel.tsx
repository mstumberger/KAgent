// The read-only panel of a shipped workflow's tab (flow-canvas.md section 6): the fields of the chosen step, and the ways to change it.
import type { Row, Step } from "../../settings/workflows/api";
import type { NodeRef } from "./definitionToFlow";

const MARKS = { start: "The run starts here.", gate: "The run waits until you approve the plan.", end: "The run ends here." } as const;

const empty = (v: unknown) => v === null || v === undefined || v === "" || (typeof v === "object" && Object.keys(v).length === 0);

function word(key: string, v: unknown): string {
  if (key === "worker" && typeof v === "object") {
    const w = v as { kind: string; profile: string };
    return `${w.kind} ${w.profile}`;
  }
  if (key === "on_changes" && typeof v === "object") {
    const o = v as { back_to: string; max_rounds: number; then: string };
    return `back to ${o.back_to}, at most ${o.max_rounds} ${o.max_rounds === 1 ? "round" : "rounds"}, then the ${o.then}`;
  }
  if (typeof v === "boolean") return v ? "yes" : "no";
  if (Array.isArray(v)) return v.map(String).join(", ");
  return typeof v === "object" ? JSON.stringify(v) : String(v);
}

/** The fields a step is read by come first, the rest after them in the daemon's order. */
const FIRST = ["id", "role", "worker", "model", "gate", "for_each", "parallel", "on_changes", "do"];
const place = (key: string) => (FIRST.includes(key) ? FIRST.indexOf(key) : FIRST.length);

function Fields({ step }: { step: Step }) {
  return (
    <dl>
      {Object.entries(step)
        .filter(([, v]) => !empty(v))
        .sort(([a], [b]) => place(a) - place(b))
        .map(([k, v]) => (
          <div key={k} data-field={k}>
            <dt>{k.replace(/_/g, " ")}</dt>
            <dd>{word(k, v)}</dd>
          </div>
        ))}
    </dl>
  );
}

interface Props {
  row: Row;
  chosen: NodeRef | undefined;
  onEdit: () => void;
  onDuplicate?: () => void;
}

export default function SidePanel({ row, chosen, onEdit, onDuplicate }: Props) {
  const step = chosen && "step" in chosen ? row.steps[chosen.step] : undefined;
  return (
    <aside className="fl-side" aria-label="Details">
      <h3>{step ? `Step ${step.id}` : row.name}</h3>
      {step ? <Fields step={step} /> : chosen && "mark" in chosen ? <p>{MARKS[chosen.mark]}</p> : <p>{row.description}</p>}
      {!chosen && <p className="fl-none">Select a step to see its fields.</p>}
      <p className="fl-none">A shipped workflow is read-only: you can move its boxes. Duplicate it to change it.</p>
      <div className="row">
        <button type="button" data-tool="duplicate" disabled={!onDuplicate} onClick={onDuplicate}>Duplicate</button>
        <button type="button" onClick={onEdit}>Edit in Settings</button>
      </div>
    </aside>
  );
}
