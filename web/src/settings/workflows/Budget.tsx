// The budget of a definition, read-only (workflows.md section 17.2): what a run and a task may use, the stall limit and the limits of a step.
// The owner sets them in the file; the form keeps them when it saves.
import type { Budget, BudgetLimits, Step } from "./api";

const text = (l: BudgetLimits | undefined | null): string => {
  const parts = [l?.requests ? `${l.requests} requests` : "", l?.tokens ? `${l.tokens} tokens` : "", l?.minutes ? `${l.minutes} minutes` : ""].filter(Boolean);
  return parts.length > 0 ? `at most ${parts.join(", ")}` : "";
};

export function BudgetTable({ budget, steps }: { budget: Budget | undefined; steps: Step[] }) {
  const rows: [string, string][] = [];
  if (text(budget?.run)) rows.push(["Run", text(budget?.run)]);
  if (text(budget?.task)) rows.push(["Each task", text(budget?.task)]);
  const stall = budget?.stall;
  const s = [stall?.minutes ? `${stall.minutes} minutes without progress` : "", stall?.requests ? `${stall.requests} requests without progress` : "", stall?.repeats ? `the same call ${stall.repeats} times in a row` : ""].filter(Boolean);
  if (s.length > 0) rows.push(["Stall limit", s.join(", ")]);
  for (const step of steps) if (text(step.budget)) rows.push([`Step ${step.id}`, text(step.budget)]);
  if (rows.length === 0) return null;
  return (
    <div className="wf-table-wrap">
      <table className="wf-table" aria-label="Budget">
        <thead>
          <tr>
            <th>Budget</th>
            <th>Limit</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(([k, v]) => (
            <tr key={k} data-budget={k}>
              <td>{k}</td>
              <td>{v}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className="hint">A task that reaches a limit waits for you on its run page: raise it, pick another model, or stop it. Set in the file; saving the form keeps it.</p>
    </div>
  );
}
