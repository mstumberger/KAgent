// Budgets and the stall limit on the run page (workflows.md section 17.8): a bar per limit with what is used, the numbers the daemon computed
// from the engine's own functions, and the three choices of a task that waits for the owner: Raise, Continue with another model, Stop.
// Everything a worker or a tool wrote (a reason) is shown as text, never as HTML.
import { useEffect, useState } from "react";
import { api } from "../../api";
import ChooserField from "../../components/chooser/ChooserField";
import type { PickerModel } from "../../picker";
import { errorMessage, runsApi, type BudgetRow, type Hold, type Limits, type Run, type Task } from "./api";

const UNITS = ["requests", "tokens", "minutes"] as const;
type Unit = (typeof UNITS)[number];

const usedOf = (row: BudgetRow, unit: Unit): number => (unit === "minutes" ? Math.floor(row.used.seconds / 60) : row.used[unit]);

/** A bar for each limit that is set (a unit with no limit has no bar). */
export function Bars({ row, kind, label }: { row: BudgetRow | undefined; kind: string; label: string }) {
  const set = row ? UNITS.filter((u) => row.limits[u] !== undefined) : [];
  if (!row || set.length === 0) return null;
  return (
    <div className="rn-budget" data-budget={kind}>
      <strong>{label}</strong>
      {set.map((u) => {
        const limit = row.limits[u] as number;
        const used = usedOf(row, u);
        const pct = Math.max(0, Math.min(100, Math.round((used / limit) * 100)));
        const warned = row.warned?.[u];
        return (
          <div key={u} className="rn-bar" data-unit={u} data-full={used >= limit} data-warned={warned}>
            <span className="rn-bar-text">{u} {used} of {limit}</span>
            <span className="rn-bar-track" role="progressbar" aria-label={`${label}: ${u}`} aria-valuemin={0} aria-valuemax={limit} aria-valuenow={Math.min(used, limit)}>
              <i style={{ width: `${pct}%` }} />
              {warned !== undefined && <b className="rn-bar-mark" data-level={warned} title={`a notice was sent at ${warned}%`} style={{ left: `${warned}%` }} />}
            </span>
          </div>
        );
      })}
    </div>
  );
}

/** The run's own limits, the stall limit and the limits that were passed. */
export function RunBudget({ run }: { run: Run }) {
  const b = run.budget;
  const over = run.over ?? [];
  const stall = b?.stall;
  if (!b && over.length === 0) return null;
  return (
    <div className="rn-budgets" data-budgets="run">
      {b && <Bars row={b.run} kind="run" label="Budget of the run" />}
      {stall && (
        <p className="rn-none" data-stall="">
          Stall limit: {[stall.minutes ? `${stall.minutes} minutes without progress` : "", stall.requests ? `${stall.requests} requests without progress` : "", stall.repeats ? `the same call ${stall.repeats} times in a row` : ""].filter(Boolean).join(", ")}
        </p>
      )}
      {over.map((o) => (
        <p key={`${o.scope}${o.task}${o.unit}`} className="rn-over" data-over={o.unit}>
          Over its limit: {o.scope === "run" ? "the run" : `task ${o.task}`}, {o.unit} {o.used} of {o.limit} (the last answer passed the limit)
        </p>
      ))}
    </div>
  );
}

export function TaskBudget({ run, task }: { run: Run; task: Task }) {
  return <Bars row={run.budget?.tasks[task.id]} kind={`task-${task.id}`} label={`Budget of ${task.id}`} />;
}

/** "at its budget" or "stalled" for a task that waits for the owner, else nothing. */
export function holdWord(t: Task): string {
  const h = t.park?.hold;
  return !h || t.state !== "parked" ? "" : h.kind === "stall" ? "stalled" : "at its budget";
}

function suggestion(h: Hold): number {
  return Math.ceil(h.limit * 1.5) + (h.used > h.limit * 1.5 ? h.used - h.limit : 0);
}

/** A task parked at a hold: what it used, and the owner's choices. */
export function HoldCard({ run, task, onError, onChanged }: { run: Run; task: Task; onError: (m: string) => void; onChanged: (r: Run) => void }) {
  const hold = task.park?.hold as Hold;
  const budget = hold.kind === "budget";
  const [busy, setBusy] = useState(false);
  const [limit, setLimit] = useState(String(budget ? suggestion(hold) : ""));
  const [model, setModel] = useState("");
  const [models, setModels] = useState<PickerModel[]>([]);
  useEffect(() => {
    let live = true;
    void api.get<{ chat?: PickerModel[] }>("/api/models").then(
      (r) => {
        if (live) setModels(r.chat ?? []);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);
  const unit = hold.unit as Unit;
  const n = Number(limit);
  const valid = Number.isInteger(n) && n > hold.used;
  const raiseBody = (): Limits => ({ [unit]: n });
  const act = (f: () => Promise<Run>) => {
    setBusy(true);
    f().then(
      (r) => {
        onChanged(r);
        onError("");
      },
      (e) => onError(errorMessage(e)),
    ).finally(() => setBusy(false));
  };
  const runScope = budget && hold.scope === "run";
  return (
    <div className="rn-parked rn-hold" data-task={task.id} data-hold={hold.kind}>
      <div className="rn-parked-line" data-hold-reason="">{task.park?.reason}</div>
      <div className="rn-hold-choices">
        {budget ? (
          <div className="rn-hold-choice" data-choice="raise">
            <label>
              New limit of {hold.unit}{runScope ? " for the whole run" : " for this task"}
              <input type="number" min={hold.used + 1} step={1} value={limit} aria-label={`New limit of ${hold.unit} for ${task.id}`} onChange={(e) => setLimit(e.target.value)} />
            </label>
            <button type="button" className="primary" disabled={busy || !valid} aria-label={`Raise the budget of ${task.id}`} onClick={() => act(() => runsApi.raise(run.id, task.id, { scope: hold.scope, ...raiseBody() }))}>Raise</button>
            {!valid && <span className="rn-none" data-hint="">It must be above {hold.used}.</span>}
          </div>
        ) : (
          <div className="rn-hold-choice" data-choice="continue">
            <button type="button" className="primary" disabled={busy} aria-label={`Continue ${task.id}`} onClick={() => act(() => runsApi.continueTask(run.id, task.id))}>Continue</button>
          </div>
        )}
        <div className="rn-hold-choice" data-choice="model">
          <ChooserField ariaLabel={`Another model for ${task.id}`} models={models} value={model} none={{ label: "(choose a model)" }} keptHint={() => "not in the list"} onChange={setModel} />
          <button
            type="button"
            disabled={busy || !model || runScope || (budget && !valid)}
            aria-label={`Continue ${task.id} with another model`}
            onClick={() => act(() => runsApi.switchModel(run.id, task.id, { model, ...(budget ? raiseBody() : {}) }))}
          >
            Continue with this model
          </button>
          {runScope && <span className="rn-none" data-hint="">Raise the run's budget first: another model does not make room.</span>}
          {budget && !runScope && <span className="rn-none" data-hint="">It uses the new limit above too.</span>}
        </div>
        <div className="rn-hold-choice" data-choice="stop">
          <button type="button" className="danger" disabled={busy} aria-label={`Drop ${task.id}`} onClick={() => act(() => runsApi.decide(run.id, task.id, "drop"))}>Stop: drop the task</button>
        </div>
      </div>
    </div>
  );
}
