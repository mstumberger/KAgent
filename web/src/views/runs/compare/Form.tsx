// The Compare form (workflows.md section 22.2): one task, a workflow, a limit for each candidate, and 2 to 4 workers to try it. Started by the
// owner only; the cost is several runs, and the form says so.
import { useEffect, useState } from "react";
import { api } from "../../../api";
import Select from "../../../settings/Select";
import { useStore } from "../../../store";
import { errorMessage, runsApi, type WorkflowInfo } from "../api";
import { amountText, compareApi, type Comparison, type Estimate, type WorkerSpec } from "./api";

interface Workers {
  subagent: string[];
  coder: { name: string; mode: string }[];
}

interface Row {
  kind: "subagent" | "coder";
  profile: string;
  model: string;
}

const blank = (): Row => ({ kind: "subagent", profile: "implementer", model: "" });

/** A workflow a comparison can use: an implementer and a reviewer, no planner. */
export const comparable = (w: WorkflowInfo): boolean => !w.steps.some((s) => s.role === "planner") && w.steps.some((s) => s.role === "implementer") && w.steps.some((s) => s.role === "reviewer");

const whole = (v: string): number | undefined => (/^[1-9][0-9]*$/.test(v.trim()) ? Number(v.trim()) : undefined);

export default function CompareForm({ projects, onStarted, onCancel }: { projects: string[]; onStarted: (c: Comparison) => void; onCancel: () => void }) {
  const s = useStore();
  const [workflows, setWorkflows] = useState<WorkflowInfo[]>([]);
  const [workers, setWorkers] = useState<Workers>({ subagent: ["implementer"], coder: [] });
  const [known, setKnown] = useState<{ path: string }[]>([]);
  const [workflow, setWorkflow] = useState("");
  const [project, setProject] = useState("");
  const [goal, setGoal] = useState("");
  const [limits, setLimits] = useState({ requests: "", tokens: "", minutes: "" });
  const [rows, setRows] = useState<Row[]>([blank(), blank()]);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [estimate, setEstimate] = useState<Estimate | null>(null);
  useEffect(() => {
    let live = true;
    runsApi.workflows().then(
      (r) => {
        if (!live) return;
        const usable = r.workflows.filter(comparable);
        setWorkflows(usable);
        setWorkflow((w) => w || usable[0]?.name || "");
        const w = (r as unknown as { workers?: Workers }).workers;
        if (w) setWorkers(w);
      },
      (e) => live && setError(errorMessage(e)),
    );
    api.get<{ projects: { path: string }[] }>("/api/projects").then(
      (r) => live && setKnown(r.projects ?? []),
      () => {
        // a daemon without the route: the projects of the runs only
      },
    );
    return () => {
      live = false;
    };
  }, []);
  const open = s.activeSession ? s.metas[s.activeSession]?.project ?? "" : "";
  const options = [...new Set([...(open ? [open] : []), ...known.map((k) => k.path), ...projects])];
  useEffect(() => {
    setProject((p) => p || options[0] || "");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [known.length, projects.length, open]);
  const info = workflows.find((w) => w.name === workflow);
  const set = (i: number, patch: Partial<Row>) => {
    setEstimate(null);
    setRows((rs) => rs.map((r, j) => (j === i ? { ...r, ...patch } : r)));
  };
  const limit = { requests: whole(limits.requests), tokens: whole(limits.tokens), minutes: whole(limits.minutes) };
  const hasLimit = limit.requests !== undefined || limit.tokens !== undefined || limit.minutes !== undefined;
  const names = (kind: Row["kind"]) => (kind === "coder" ? workers.coder.filter((c) => c.mode === "edit").map((c) => c.name) : workers.subagent);
  const specs = (): WorkerSpec[] => rows.map((r) => ({ kind: r.kind, profile: r.profile, ...(r.kind === "subagent" && r.model.trim() ? { model: r.model.trim() } : {}) }));
  const ask = () => {
    if (busy || !workflow) return;
    setBusy(true);
    setError("");
    compareApi.estimate({ workflow, workers: specs() }).then(
      (e) => setEstimate(e),
      (err) => setError(errorMessage(err)),
    ).finally(() => setBusy(false));
  };
  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    if (busy || !workflow || !project || !goal.trim() || !hasLimit) return;
    setBusy(true);
    const list = specs();
    const budget = Object.fromEntries(Object.entries(limit).filter(([, v]) => v !== undefined));
    compareApi.start({ workflow, project, goal: goal.trim(), budget, workers: list }).then(
      (c) => onStarted(c),
      (err) => setError(errorMessage(err)),
    ).finally(() => setBusy(false));
  };
  return (
    <form className="rn-new cmp-form" onSubmit={submit} aria-label="Compare" onKeyDown={(e) => e.key === "Escape" && onCancel()}>
      <h2>Compare workers on one task</h2>
      <p className="rn-none">
        The same task runs once per worker, each in its own git worktree from the same commit, with the same checks, the same limit and the same reviewer.
        The reviewer is not told who made which. This costs one run per worker. Nothing is merged, and nothing picks a winner for you.
      </p>
      <label>
        <span>Workflow</span>
        <Select value={workflow} onChange={(e) => { setEstimate(null); setWorkflow(e.target.value); }}>
          {workflows.length === 0 && <option value="">No workflow fits: it needs an implementer, a reviewer and no planner</option>}
          {workflows.map((w) => (
            <option key={w.name} value={w.name}>{w.name}</option>
          ))}
        </Select>
      </label>
      {info && <p className="rn-none">{info.description}</p>}
      <label>
        <span>Project</span>
        <Select value={project} onChange={(e) => setProject(e.target.value)}>
          {options.length === 0 && <option value="">No project known</option>}
          {options.map((p) => (
            <option key={p} value={p}>{p.split("/").filter(Boolean).pop() ?? p} ({p})</option>
          ))}
        </Select>
      </label>
      <label>
        <span>The task</span>
        <textarea rows={5} value={goal} onChange={(e) => setGoal(e.target.value)} placeholder="One task, as you would say it" />
      </label>
      <fieldset className="cmp-limits">
        <legend>Limit for each candidate (at least one)</legend>
        <label><span>Requests</span><input type="text" inputMode="numeric" aria-label="Requests for each candidate" value={limits.requests} onChange={(e) => setLimits({ ...limits, requests: e.target.value })} /></label>
        <label><span>Tokens</span><input type="text" inputMode="numeric" aria-label="Tokens for each candidate" value={limits.tokens} onChange={(e) => setLimits({ ...limits, tokens: e.target.value })} /></label>
        <label><span>Minutes</span><input type="text" inputMode="numeric" aria-label="Minutes for each candidate" value={limits.minutes} onChange={(e) => setLimits({ ...limits, minutes: e.target.value })} /></label>
      </fieldset>
      <fieldset className="cmp-workers">
        <legend>Workers to try (2 to 4)</legend>
        {rows.map((r, i) => (
          <div key={i} className="cmp-worker" data-worker={i}>
            <Select value={r.kind} aria-label={`Kind of worker ${i + 1}`} onChange={(e) => set(i, { kind: e.target.value as Row["kind"], profile: names(e.target.value as Row["kind"])[0] ?? "", model: "" })}>
              <option value="subagent">Subagent</option>
              <option value="coder">Coding agent</option>
            </Select>
            <Select value={r.profile} aria-label={`Profile of worker ${i + 1}`} onChange={(e) => set(i, { profile: e.target.value })}>
              {names(r.kind).map((p) => (
                <option key={p} value={p}>{p}</option>
              ))}
            </Select>
            {r.kind === "subagent" && <input type="text" aria-label={`Model of worker ${i + 1}`} placeholder="a model ref or a route; empty: the profile's own" value={r.model} onChange={(e) => set(i, { model: e.target.value })} />}
            {rows.length > 2 && <button type="button" aria-label={`Remove worker ${i + 1}`} onClick={() => { setEstimate(null); setRows((rs) => rs.filter((_, j) => j !== i)); }}>Remove</button>}
          </div>
        ))}
        {rows.length < 4 && <button type="button" onClick={() => { setEstimate(null); setRows([...rows, blank()]); }}>Add a worker</button>}
      </fieldset>
      {estimate && (
        <section className="cmp-estimate" aria-label="Estimated cost" data-estimate>
          <h3>Estimated cost</h3>
          {estimate.candidates.map((c, i) => (
            <div key={i} className="cmp-est-row" data-est-worker={i}>
              <strong>{c.worker.profile}{c.worker.model ? ` (${c.worker.model})` : ""}</strong>
              <span data-est-total={i}>{amountText(c.total)}</span>
              <ul>
                {c.parts.map((p) => (
                  <li key={p.role} data-est-part={`${i}-${p.role}`}>
                    {p.role}: {amountText(p.cost)}
                    {p.runs > 0 && p.inputTokens !== null && ` - ${p.inputTokens} in / ${p.outputTokens ?? 0} out from ${p.runs} recorded run${p.runs === 1 ? "" : "s"}${p.few ? " (few)" : ""}`}
                  </li>
                ))}
              </ul>
            </div>
          ))}
          <p data-est-sum>All together: {amountText(estimate.total)}</p>
          <p className="rn-none">{estimate.basis}</p>
        </section>
      )}
      {error && <div className="rn-error" role="alert">{error}</div>}
      <div className="rn-actions">
        <button type="button" disabled={busy || !workflow} onClick={ask}>Estimate the cost</button>
        <button type="submit" className="primary" disabled={busy || !goal.trim() || !project || !workflow || !hasLimit}>Start comparison</button>
        <button type="button" onClick={onCancel}>Cancel</button>
      </div>
    </form>
  );
}
