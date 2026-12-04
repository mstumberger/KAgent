// The project's provider rule on a run (workflows.md section 21, routes.md section 12.7): the rule in words and, before approval, each
// worker it refuses with the reason. The server refuses the approval while one is listed; this card says why before the owner tries.
import type { Run } from "./api";

export function RuleCard({ run }: { run: Run }) {
  const rule = run.providerRule;
  if (!rule) return null;
  const refused = rule.refused ?? [];
  return (
    <div className={`rn-rule${refused.length ? " refused" : ""}`} data-testid="run-provider-rule" role={refused.length ? "alert" : undefined}>
      <div>Provider rule: {rule.text}.</div>
      {refused.length > 0 && (
        <>
          <ul className="rn-rule-refused" aria-label="Workers the rule refuses">
            {refused.map((r) => (
              <li key={`${r.task}-${r.role}`} data-refused={`${r.task || "run"}:${r.role}`}>
                <span className="rn-id">{r.task || "run"}</span> {r.role} ({r.worker}): <span className="rn-rule-why">{r.why}</span>
              </li>
            ))}
          </ul>
          <div className="rn-none">Approval is refused while a worker is listed: change the task&apos;s class, edit the plan, or change the rule in Settings, Project rules.</div>
        </>
      )}
    </div>
  );
}
