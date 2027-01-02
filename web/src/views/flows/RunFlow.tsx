// "Run" on a flow's tab (flow-canvas.md section 13): the goal and the project, and the daemon's answer.
import { useEffect, useState, type FormEvent } from "react";
import { api, ApiError } from "../../api";
import Select from "../../settings/Select";
import { patch, useStore } from "../../store";
import { flowsApi } from "./flowApi";

export default function RunFlow({ name, dirty }: { name: string; dirty: boolean }) {
  const s = useStore();
  const [open, setOpen] = useState(false);
  const [projects, setProjects] = useState<string[]>([]);
  const [project, setProject] = useState("");
  const [goal, setGoal] = useState("");
  const [error, setError] = useState("");
  const [run, setRun] = useState("");
  const [busy, setBusy] = useState(false);
  const current = s.activeSession ? (s.metas[s.activeSession]?.project ?? "") : "";
  useEffect(() => {
    if (!open) return;
    let live = true;
    api.get<{ projects?: { path: string }[] }>("/api/projects").then(
      (r) => {
        if (live) setProjects((r.projects ?? []).map((x) => x.path));
      },
      () => {},
    );
    return () => {
      live = false;
    };
  }, [open]);
  const options = [...new Set([current, ...projects].filter(Boolean))];
  const picked = project || options[0] || "";
  const start = (e: FormEvent) => {
    e.preventDefault();
    if (busy || !picked || !goal.trim()) return;
    setBusy(true);
    setError("");
    setRun("");
    flowsApi.run(name, picked, goal.trim()).then(
      (r) => {
        setRun(r.id);
        setOpen(false);
        setBusy(false);
      },
      (err: unknown) => {
        setError(err instanceof ApiError || err instanceof Error ? err.message : String(err));
        setBusy(false);
      },
    );
  };
  return (
    <div className="fl-run">
      <button type="button" data-tool="run" disabled={dirty} title={dirty ? "Save first: a run takes the saved flow" : "Start a run of this flow"} aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        Run
      </button>
      {run && (
        <p role="status">
          The run started. <button type="button" data-open-run={run} onClick={() => patch({ view: "runs", placeId: run, placeSub: null })}>Open run</button>
        </p>
      )}
      {open && !dirty && (
        <form aria-label="Run this flow" onSubmit={start}>
          <label className="ui-field">
            <span className="ui-field-label">Goal</span>
            <textarea aria-label="Goal" rows={3} value={goal} onChange={(e) => setGoal(e.target.value)} />
          </label>
          <label className="ui-field">
            <span className="ui-field-label">Project</span>
            <Select aria-label="Project" value={picked} onChange={(e) => setProject(e.target.value)}>
              {options.length === 0 && <option value="">No project known</option>}
              {options.map((o) => (
                <option key={o} value={o}>
                  {o}
                </option>
              ))}
            </Select>
          </label>
          <button type="submit" className="primary" disabled={busy || !goal.trim() || !picked}>
            Start run
          </button>
        </form>
      )}
      {error && <p className="sb-error" role="alert" data-error="run">{error}</p>}
    </div>
  );
}
