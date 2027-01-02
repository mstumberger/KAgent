// The side panel of an own workflow's tab (flow-canvas.md section 11): Save and Discard, and the editor of what is selected. A step is
// edited by the card of Settings -> Workflows; the daemon's validator has the last word.
import type { PickerModel } from "../../picker";
import { stepOfError, type Definition, type Step, type Workers } from "../../settings/workflows/api";
import StepCard from "../../settings/workflows/StepCard";
import { removeStep, setRounds, setStep } from "./draft";

/** What is selected on the canvas: a step (by its place), the back wire of a step, a mark, or nothing. */
export type Chosen = { step: number } | { wire: number } | { mark: "start" | "gate" | "end" } | null;

const MARKS = { start: "The run starts here.", gate: "The run waits until you approve the plan. Delete this box to run without asking.", end: "The run ends here." } as const;

interface Props {
  def: Definition;
  chosen: Chosen;
  dirty: boolean;
  busy: boolean;
  serverError: string;
  workers: Workers;
  models: PickerModel[];
  onChange: (def: Definition) => void;
  onSave: () => void;
  onDiscard: () => void;
  onEdit: () => void;
}

export default function DraftPanel({ def, chosen, dirty, busy, serverError, workers, models, onChange, onSave, onDiscard, onEdit }: Props) {
  const index = chosen && "step" in chosen ? chosen.step : -1;
  const step: Step | undefined = def.steps[index];
  const wired = chosen && "wire" in chosen ? def.steps[chosen.wire] : undefined;
  const refusedHere = serverError && stepOfError(serverError) === index ? serverError : undefined;
  return (
    <aside className="fl-side fl-edit" aria-label="Details">
      <div className="row fl-save">
        <button type="button" className="primary" data-tool="save" disabled={!dirty || busy} onClick={onSave}>
          Save
        </button>
        <button type="button" data-tool="discard" disabled={!dirty || busy} onClick={onDiscard}>
          Discard
        </button>
        <span className="hint" role="status">
          {dirty ? "Unsaved changes" : "Saved"}
        </span>
      </div>
      {serverError && (
        <p className="sb-error" role="alert" data-error="save">
          {serverError}
        </p>
      )}
      <h3>{step ? `Step ${step.id}` : wired ? "Review rounds" : def.name}</h3>
      {step ? (
        <StepCard
          key={index}
          step={step}
          index={index}
          count={def.steps.length}
          workers={workers}
          models={models}
          implementers={def.steps.slice(0, index).filter((s) => s.role === "implementer").map((s) => s.id)}
          error={refusedHere}
          canMove={() => false}
          onMove={() => {}}
          onChange={(next) => onChange(setStep(def, index, next))}
          onRemove={() => onChange(removeStep(def, index))}
        />
      ) : wired?.on_changes ? (
        <label className="ui-field">
          <span className="ui-field-label">
            Rounds of {wired.id} before you decide
          </span>
          <input type="number" min={1} max={5} step={1} aria-label="Review rounds" value={wired.on_changes.max_rounds} onChange={(e) => chosen && "wire" in chosen && onChange(setRounds(def, chosen.wire, Number(e.target.value)))} />
          <span className="hint">
            Findings go back to {wired.on_changes.back_to}. Delete the wire to stop sending them back. 1 to 5.
          </span>
        </label>
      ) : chosen && "mark" in chosen ? (
        <p>{MARKS[chosen.mark]}</p>
      ) : (
        <>
          <label className="ui-field">
            <span className="ui-field-label">Description</span>
            <input aria-label="Workflow description" value={def.description} onChange={(e) => onChange({ ...def, description: e.target.value })} />
          </label>
          <p className="fl-none">Select a step to edit it. Draw the wire from the reviewer back to the implementer to send findings back.</p>
        </>
      )}
      <button type="button" onClick={onEdit}>
        Edit in Settings
      </button>
    </aside>
  );
}

