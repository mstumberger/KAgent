// One step of the form (workflows.md section 12.5): its id, the worker, the model, and the fields of its role. The daemon's validator
// has the last word; the sentence it answers for this step is shown under the card.
import ChooserField from "../../components/chooser/ChooserField";
import type { PickerModel } from "../../picker";
import { CODER_MODELS } from "../coders/models";
import { ROLE_ABOUT, hasWorker, type Step, type Workers } from "./api";
import Select from "../Select";
import ProtectField from "./ProtectField";

interface Props {
  step: Step;
  index: number;
  count: number;
  workers: Workers;
  models: PickerModel[];
  /** The implementer steps before this one: where a reviewer's findings go back to. */
  implementers: string[];
  error?: string;
  onChange: (step: Step) => void;
  onRemove: () => void;
  onMove: (by: -1 | 1) => void;
  /** Whether a move keeps the order of the roles (the engine's rule). */
  canMove: (by: -1 | 1) => boolean;
}

const MOVE_WHY = "The roles run in a fixed order (planner, implementer, reviewer, orchestrator), so this step cannot change places.";

/** The value of the worker select: `kind:profile`. */
const valueOf = (s: Step) => (s.worker ? `${s.worker.kind}:${s.worker.profile}` : "");

export default function StepCard({ step, index, count, workers, models, implementers, error, onChange, onRemove, onMove, canMove }: Props) {
  const set = (patch: Partial<Step>) => onChange({ ...step, ...patch });
  const coders = workers.coder.filter((c) => (step.role === "implementer" ? c.mode === "edit" : c.mode === "plan"));
  const known = [...workers.subagent.map((p) => `subagent:${p}`), ...coders.map((c) => `coder:${c.name}`)];
  const current = valueOf(step);
  const coder = step.worker?.kind === "coder";
  const pick = (value: string) => {
    const [kind, ...rest] = value.split(":");
    // A model ref of a subagent and a model name of a coding agent are not each other's: a change of kind drops the model.
    set({ worker: { kind: kind as "subagent" | "coder", profile: rest.join(":") }, ...(kind !== step.worker?.kind ? { model: null } : {}) });
  };
  const key = `step-${index}`;
  return (
    <fieldset className="wf-step" data-step={step.id} data-role={step.role} aria-invalid={!!error}>
      <legend>
        <span className="wf-step-n">{index + 1}</span> {step.role}
      </legend>
      <p className="hint">{ROLE_ABOUT[step.role]}</p>
      <div className="wf-step-fields">
        <label className="ui-field">
          <span className="ui-field-label">Step id</span>
          <input value={step.id} aria-label={`Step ${index + 1} id`} onChange={(e) => set({ id: e.target.value })} />
        </label>
        {hasWorker(step.role) && (
          <label className="ui-field">
            <span className="ui-field-label">Worker</span>
            <Select value={current} aria-label={`Step ${index + 1} worker`} onChange={(e) => pick(e.target.value)}>
              {!known.includes(current) && <option value={current}>{step.worker ? `${step.worker.profile} (missing)` : "choose a worker"}</option>}
              <optgroup label="Subagent profiles">
                {workers.subagent.map((p) => (
                  <option key={p} value={`subagent:${p}`}>
                    {p}
                  </option>
                ))}
              </optgroup>
              {coders.length > 0 && (
                <optgroup label="Coding agents">
                  {coders.map((c) => (
                    <option key={c.name} value={`coder:${c.name}`}>
                      {c.name}
                    </option>
                  ))}
                </optgroup>
              )}
            </Select>
          </label>
        )}
        {hasWorker(step.role) && (
          <div className="ui-field">
            <span className="ui-field-label">Model</span>
            {coder ? (
              <>
                <input list={`${key}-models`} value={step.model ?? ""} aria-label={`Step ${index + 1} model`} placeholder="the profile's model" onChange={(e) => set({ model: e.target.value.trim() || null })} />
                <datalist id={`${key}-models`}>
                  {CODER_MODELS.map((m) => (
                    <option key={m} value={m} />
                  ))}
                </datalist>
                <span className="hint">The coding tool&apos;s own model name; empty: the profile&apos;s.</span>
              </>
            ) : (
              <ChooserField ariaLabel={`Step ${index + 1} model`} models={models} value={step.model ?? ""} none={{ label: "The profile's model" }} keptHint={() => "the providers no longer list it"} onChange={(model) => set({ model: model || null })} />
            )}
          </div>
        )}
        {step.role === "planner" && (
          <label className="ui-toggle-line">
            <input type="checkbox" checked={step.gate === "owner"} aria-label="You approve the plan" onChange={(e) => set({ gate: e.target.checked ? "owner" : null })} />
            <span>You approve the plan before any worker starts</span>
          </label>
        )}
        {step.role === "implementer" && (
          <label className="ui-field">
            <span className="ui-field-label">Worker for hard tasks</span>
            <Select
              value={step.hard ? `${step.hard.worker.kind}:${step.hard.worker.profile}` : ""}
              aria-label={`Step ${index + 1} worker for hard tasks`}
              onChange={(e) => {
                const v = e.target.value;
                if (!v) return set({ hard: null });
                const [kind, ...rest] = v.split(":");
                set({ hard: { worker: { kind: kind as "subagent" | "coder", profile: rest.join(":") }, ...(kind !== step.hard?.worker.kind || !step.hard?.model ? {} : { model: step.hard.model }) } });
              }}
            >
              <option value="">none: one worker for every task</option>
              {workers.subagent.map((p) => (
                <option key={p} value={`subagent:${p}`}>
                  {p}
                </option>
              ))}
              {coders.map((c) => (
                <option key={c.name} value={`coder:${c.name}`}>
                  {c.name} (coding agent)
                </option>
              ))}
            </Select>
            <span className="hint">The planner marks each task routine or hard and you can change it before you approve. Routine tasks go to the worker above, hard ones to this one. Without it the class is not used.</span>
          </label>
        )}
        {step.role === "implementer" && (
          <label className="ui-field">
            <span className="ui-field-label">Workers at once</span>
            <input type="number" min={1} max={8} step={1} value={step.parallel ?? 1} aria-label={`Step ${index + 1} workers at once`} onChange={(e) => set({ parallel: e.target.value === "" ? null : Number(e.target.value) })} />
            <span className="hint">1 to 8 tasks at the same time. Tasks that touch the same files never run together.</span>
          </label>
        )}
        {step.role === "implementer" && (
          <label className="ui-toggle-line">
            <input type="checkbox" checked={step.isolation === "worktree"} aria-label="Each task works in its own git worktree" onChange={(e) => set({ isolation: e.target.checked ? "worktree" : null })} />
            <span>Each task works in its own git worktree, on its own branch</span>
            <span className="hint">The project must be a git repository with a commit. A task that depends on another starts on that task's branch. KAgent commits each round there and never pushes or merges.</span>
          </label>
        )}
        {step.role === "implementer" && <ProtectField label={`Step ${index + 1} protected paths`} value={step.protect ?? []} onChange={(protect) => set({ protect })} />}
        {step.role === "reviewer" && (
          <>
            <label className="ui-field">
              <span className="ui-field-label">Findings go back to</span>
              <Select value={step.on_changes?.back_to ?? ""} aria-label="Findings go back to" onChange={(e) => set({ on_changes: e.target.value ? { back_to: e.target.value, max_rounds: step.on_changes?.max_rounds ?? 3, then: "owner" } : null })}>
                <option value="">no implementer step</option>
                {implementers.map((id) => (
                  <option key={id} value={id}>
                    {id}
                  </option>
                ))}
              </Select>
            </label>
            <label className="ui-field">
              <span className="ui-field-label">Review rounds</span>
              <input
                type="number"
                min={1}
                max={5}
                step={1}
                disabled={!step.on_changes}
                value={step.on_changes?.max_rounds ?? ""}
                aria-label="Review rounds"
                onChange={(e) => step.on_changes && set({ on_changes: { ...step.on_changes, max_rounds: Number(e.target.value) } })}
              />
              <span className="hint">1 to 5 rounds of review and fixes; then you decide: one more round, accept, or drop the task.</span>
            </label>
          </>
        )}
      </div>
      {error && (
        <p className="ui-inline-bad" role="alert" data-error={key}>
          {error}
        </p>
      )}
      <div className="row wf-step-actions">
        <button type="button" disabled={!canMove(-1)} title={canMove(-1) ? "Move up" : MOVE_WHY} aria-label={`Move step ${index + 1} up`} onClick={() => onMove(-1)}>
          Up
        </button>
        <button type="button" disabled={!canMove(1)} title={canMove(1) ? "Move down" : MOVE_WHY} aria-label={`Move step ${index + 1} down`} onClick={() => onMove(1)}>
          Down
        </button>
        <button type="button" className="danger" disabled={count <= 1} aria-label={`Remove step ${index + 1}`} onClick={onRemove}>
          Remove
        </button>
      </div>
    </fieldset>
  );
}
