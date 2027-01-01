// The Overview tab (workflows.md section 8): the goal, the plan's summary, the steps of the workflow as a strip with the active
// one marked, the run's report when it ended, and what the owner can do to the run.
import { useState } from "react";
import type { Run } from "./api";
import { runsApi, errorMessage } from "./api";
import { activeStep, runWord, when } from "./model";
import Stack from "./Stack";
import Pushes from "./Pushes";
import { ChecksCard } from "./Checks";
import { UsageLine } from "./Usage";
import { RunBudget } from "./Budget";
import { JoinedBranch } from "./Team";
import { ExportCard } from "./Export";
import AddToSet from "./backtest/AddToSet";
import { PinsCard } from "./Pins";
import { ProtectCard } from "./Protect";
import StartedBy from "./StartedBy";
import { RunTime } from "./Drawings";

export default function Overview({ run, onError, onChanged, onOpen }: { run: Run; onError: (m: string) => void; onChanged: (r: Run) => void; onOpen?: (id: string) => void }) {
  const [busy, setBusy] = useState(false);
  const active = activeStep(run);
  const act = (f: () => Promise<Run>) => {
    if (busy) return;
    setBusy(true);
    f().then(
      (r) => {
        onChanged(r);
        onError("");
      },
      (e) => onError(errorMessage(e)),
    ).finally(() => setBusy(false));
  };
  const live = run.state === "planning" || run.state === "working";
  return (
    <div className="rn-overview">
      <ChecksCard run={run} onError={onError} onChanged={onChanged} />
      <div className="rn-actions">
        {live && <button type="button" onClick={() => act(() => runsApi.pause(run.id))}>Pause</button>}
        {(run.state === "paused" || run.state === "parked") && <button type="button" className="primary" onClick={() => act(() => runsApi.resume(run.id))}>{run.state === "parked" ? "Continue now" : "Continue"}</button>}
        {!(run.state === "done" || run.state === "failed" || run.state === "stopped" || run.state === "awaiting_checks") && (
          <button type="button" className="danger" onClick={() => act(() => runsApi.stop(run.id))}>Stop run</button>
        )}
      </div>
      <p className="rn-state">
        <strong>{runWord(run.state)}</strong>
        {run.state === "parked" && run.parkedUntil && <span> until {when(run.parkedUntil)}</span>}
        {run.reason && <span> ({run.reason})</span>}
      </p>
      {run.workerSandbox && run.workerSandboxWords && (
        <p className="rn-worker-sandbox hint" data-mode={run.workerSandbox.mode}>
          {run.workerSandboxWords}
        </p>
      )}
      {run.workerSandbox?.missing && (
        <p className="rn-worker-sandbox-missing" role="status">
          A worker's command did not run: no sandbox on this machine ({run.workerSandbox.missing})
        </p>
      )}
      <h3>Goal</h3>
      <p className="rn-goal">{run.goal}</p>
      <StartedBy run={run} />
      {run.planSummary && (
        <>
          <h3>Plan</h3>
          <p>{run.planSummary}</p>
        </>
      )}
      <h3>Steps</h3>
      <ol className="rn-steps" aria-label="Steps of the workflow">
        {run.definition.steps.map((s) => (
          <li key={s.id} data-active={active === s.id} aria-current={active === s.id ? "step" : undefined}>
            <span className="rn-step-role">{s.role}</span>
            <span className="rn-step-worker">{s.worker ? s.worker.profile : run.teamView && (s.role === "implementer" || s.role === "reviewer") ? "the team" : "the engine"}{s.model ? `, ${s.model}` : ""}</span>
            {s.gate && <span className="rn-step-gate">you approve</span>}
          </li>
        ))}
      </ol>
      <RunTime run={run} />
      {(run.usage || run.plannerUsage) && (
        <>
          <h3>Usage</h3>
          <UsageLine usage={run.usage} label="Run total" kind="run" />
          <UsageLine usage={run.plannerUsage} label="of which the planner" kind="planner" />
        </>
      )}
      <RunBudget run={run} />
      <ProtectCard key={run.id} run={run} onError={onError} onChanged={onChanged} />
      <Stack run={run} onError={onError} onChanged={onChanged} />
      <Pushes run={run} onError={onError} onChanged={onChanged} />
      <JoinedBranch run={run} />
      <PinsCard run={run} onError={onError} onOpen={onOpen} />
      <ExportCard key={`export-${run.id}`} run={run} onError={onError} />
      <AddToSet key={`set-${run.id}`} run={run} />
      {run.report && (
        <>
          <h3>Report</h3>
          <pre className="rn-report">{run.report}</pre>
        </>
      )}
    </div>
  );
}
