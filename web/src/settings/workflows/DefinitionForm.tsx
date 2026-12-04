// The form of a new or an own workflow (workflows.md section 12.5): name, description and the steps. Save sends the definition; the
// daemon validates it and its sentence is shown under the step it names, or above the form.
import { useState, type FormEvent } from "react";
import type { PickerModel } from "../../picker";
import { NAME_RULE, checkOfError, freeRoles, insertAt, newStep, stepOfError, type Definition, type Role, type Step, type Workers } from "./api";
import ChecksEditor from "./ChecksEditor";
import StepCard from "./StepCard";

interface Props {
  initial: Definition;
  /** A new definition: its name is asked for. An existing one keeps its name. */
  isNew: boolean;
  workers: Workers;
  models: PickerModel[];
  busy: boolean;
  /** What the daemon refused, as it said it. */
  serverError?: string;
  onSave: (def: Definition) => void;
  onCancel: () => void;
}

/** The ids of a definition's steps may be renamed: the reviewer's `back_to` follows. */
function renamed(steps: Step[], i: number, next: Step): Step[] {
  const before = steps[i].id;
  return steps.map((s, j) => (j === i ? next : s.on_changes?.back_to === before && next.id !== before ? { ...s, on_changes: { ...s.on_changes, back_to: next.id } } : s));
}

export default function DefinitionForm({ initial, isNew, workers, models, busy, serverError, onSave, onCancel }: Props) {
  const [def, setDef] = useState<Definition>(initial);
  const [tried, setTried] = useState(false);
  const nameBad = isNew && !NAME_RULE.test(def.name);
  const descBad = def.description.trim() === "" || def.description.length > 300;
  const at = serverError ? stepOfError(serverError) : -1;
  const checkAt = serverError ? checkOfError(serverError) : null;
  const free = freeRoles(def.steps);

  const setStep = (i: number, step: Step) => setDef((d) => ({ ...d, steps: renamed(d.steps, i, step) }));
  const remove = (i: number) => setDef((d) => ({ ...d, steps: d.steps.filter((_, j) => j !== i) }));
  const add = (role: Role) =>
    setDef((d) => {
      const steps = [...d.steps];
      steps.splice(insertAt(steps, role), 0, newStep(role, steps));
      return { ...d, steps };
    });
  // A move keeps the engine's order of the roles or it is not offered.
  const rank = (r: Role) => ["planner", "implementer", "reviewer", "orchestrator"].indexOf(r);
  const canMove = (i: number, by: -1 | 1) => {
    const j = i + by;
    if (j < 0 || j >= def.steps.length) return false;
    const next = [...def.steps];
    [next[i], next[j]] = [next[j], next[i]];
    return next.every((x, k) => k === 0 || rank(next[k - 1].role) <= rank(x.role));
  };
  const move = (i: number, by: -1 | 1) =>
    setDef((d) => {
      const steps = [...d.steps];
      [steps[i], steps[i + by]] = [steps[i + by], steps[i]];
      return { ...d, steps };
    });

  const submit = (e: FormEvent) => {
    e.preventDefault();
    setTried(true);
    if (nameBad || descBad) return;
    onSave({ ...def, description: def.description.trim() });
  };

  return (
    <form className="ui-form wf-form" onSubmit={submit} noValidate aria-label={isNew ? "New workflow" : `Edit ${def.name}`}>
      {serverError && at < 0 && checkAt === null && (
        <p className="sb-error" role="alert" data-error="form">
          {serverError}
        </p>
      )}
      <label className="ui-field">
        <span className="ui-field-label">Name</span>
        <input value={def.name} readOnly={!isNew} aria-label="Workflow name" aria-invalid={tried && nameBad} onChange={(e) => setDef((d) => ({ ...d, name: e.target.value.trim() }))} />
        <span className="hint">{isNew ? "Lower case letters, digits and hyphens, at most 64. It is the file name, and it cannot change later." : "The name is the file name: to change it, duplicate and delete."}</span>
        {tried && nameBad && (
          <span className="ui-inline-bad" role="alert">
            Lower case letters, digits and hyphens, at most 64, starting with a letter or a digit.
          </span>
        )}
      </label>
      <label className="ui-field">
        <span className="ui-field-label">Description</span>
        <input value={def.description} aria-label="Workflow description" aria-invalid={tried && descBad} onChange={(e) => setDef((d) => ({ ...d, description: e.target.value }))} />
        {tried && descBad && (
          <span className="ui-inline-bad" role="alert">
            1 to 300 characters.
          </span>
        )}
      </label>
      <div className="wf-steps" aria-label="Steps">
        {def.steps.map((s, i) => (
          <StepCard
            key={i}
            step={s}
            index={i}
            count={def.steps.length}
            workers={workers}
            models={models}
            implementers={def.steps.slice(0, i).filter((x) => x.role === "implementer").map((x) => x.id)}
            error={at === i ? serverError : undefined}
            canMove={(by) => canMove(i, by)}
            onMove={(by) => move(i, by)}
            onChange={(next) => setStep(i, next)}
            onRemove={() => remove(i)}
          />
        ))}
      </div>
      <div className="row wf-add" role="group" aria-label="Add a step">
        {free.length === 0 ? (
          <span className="hint">Every role is used: a workflow has one step per role.</span>
        ) : (
          free.map((role) => (
            <button key={role} type="button" disabled={def.steps.length >= 8} onClick={() => add(role)}>
              Add {role} step
            </button>
          ))
        )}
      </div>
      <ChecksEditor checks={def.checks ?? []} error={serverError && checkAt !== null ? { at: checkAt, text: serverError } : undefined} onChange={(checks) => setDef((d) => ({ ...d, checks }))} />
      <div className="row">
        <button className="primary" type="submit" disabled={busy}>
          Save
        </button>
        <button type="button" disabled={busy} onClick={onCancel}>
          Cancel
        </button>
      </div>
    </form>
  );
}
