// Start a backtest (workflows.md section 32.3): one revision of a set, what to change (the implementer and the reviewer, never the planner),
// a limit for each replay and whether its worktrees are removed.
import { useEffect, useState } from "react";
import Select from "../../../settings/Select";
import { errorMessage, runsApi } from "../api";
import { backtestApi, type Detail, type SetDetail, type Variant } from "./api";

const ROLES = ["implementer", "reviewer"] as const;
const whole = (v: string): number | undefined => (/^[1-9][0-9]*$/.test(v.trim()) ? Number(v.trim()) : undefined);
const named = (o: Record<string, string>) => Object.fromEntries(Object.entries(o).filter(([, v]) => v.trim()).map(([k, v]) => [k, v.trim()]));

export function diskLine(d: SetDetail): string {
  const size = d.checkoutBytes === null ? "an unknown size" : `about ${(d.checkoutBytes / 1_048_576).toFixed(1)} MB`;
  const free = d.freeGb === null ? "The free space could not be read" : `${d.freeGb} GB are free`;
  return `Each replay checks out ${size}; build output comes on top. ${free}; a replay starts only with ${d.minFreeGb} GB or more.`;
}

export default function Start({ set, onStarted }: { set: SetDetail; onStarted: (d: Detail) => void }) {
  const [revision, setRevision] = useState(0);
  const [profiles, setProfiles] = useState<string[]>([]);
  const [variant, setVariant] = useState<{ models: Record<string, string>; profiles: Record<string, string> }>({ models: {}, profiles: {} });
  const [limits, setLimits] = useState({ requests: "", tokens: "", minutes: "" });
  const [remove, setRemove] = useState(true);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let live = true;
    runsApi.workflows().then(
      (r) => {
        const w = (r as unknown as { workers?: { subagent: string[]; coder: { name: string; mode: string }[] } }).workers;
        if (live && w) setProfiles([...w.subagent, ...w.coder.map((c) => c.name)]);
      },
      (e) => live && setError(errorMessage(e)),
    );
    return () => {
      live = false;
    };
  }, []);
  const changes: Variant = { models: named(variant.models), profiles: named(variant.profiles) };
  const budget = Object.fromEntries(Object.entries(limits).map(([k, v]) => [k, whole(v)]).filter(([, v]) => v !== undefined));
  const ready = Object.keys(budget).length > 0 && Object.keys(changes.models).length + Object.keys(changes.profiles).length > 0;
  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    if (busy || !ready) return;
    setBusy(true);
    backtestApi.start({ set: set.name, ...(revision ? { revision } : {}), variant: changes, budget, removeWorktrees: remove }).then(
      (d) => (setError(""), onStarted(d)),
      (err) => setError(errorMessage(err)),
    ).finally(() => setBusy(false));
  };
  const put = (key: "models" | "profiles", role: string, value: string) => setVariant((v) => ({ ...v, [key]: { ...v[key], [role]: value } }));
  return (
    <form className="rn-new cmp-form" onSubmit={submit} aria-label="Start a backtest">
      <h3>Start a backtest of {set.name}</h3>
      <p className="rn-none">
        Every run of the set is replayed from the commit it started at, with the plan it had, one after the other. Nothing is pushed or merged. A replay's
        approval cards wait for you, as in any run you start.
      </p>
      <label>
        <span>Revision</span>
        <Select value={String(revision)} aria-label="Revision to replay" onChange={(e) => setRevision(Number(e.target.value))}>
          <option value="0">the latest</option>
          {set.revisions.map((r) => (
            <option key={r.revision} value={r.revision}>{r.revision} ({r.runs.length} run{r.runs.length === 1 ? "" : "s"})</option>
          ))}
        </Select>
      </label>
      <fieldset className="cmp-workers">
        <legend>What to change (at least one)</legend>
        {ROLES.map((role) => (
          <div key={role} className="bt-role">
            <span>{role}</span>
            <Select value={variant.profiles[role] ?? ""} aria-label={`Profile of the ${role}`} onChange={(e) => put("profiles", role, e.target.value)}>
              <option value="">the recorded profile</option>
              {profiles.map((p) => (
                <option key={p} value={p}>{p}</option>
              ))}
            </Select>
            <input type="text" aria-label={`Model of the ${role}`} placeholder="a model ref or a route; empty: as recorded" value={variant.models[role] ?? ""} onChange={(e) => put("models", role, e.target.value)} />
          </div>
        ))}
      </fieldset>
      <fieldset className="cmp-limits">
        <legend>Limit for each replay (at least one)</legend>
        {(["requests", "tokens", "minutes"] as const).map((k) => (
          <label key={k}>
            <span>{k}</span>
            <input type="text" inputMode="numeric" aria-label={`${k} for each replay`} value={limits[k]} onChange={(e) => setLimits({ ...limits, [k]: e.target.value })} />
          </label>
        ))}
      </fieldset>
      <p className="rn-none" data-disk-line>{diskLine(set)}</p>
      <label className="cmp-switch">
        <input type="checkbox" checked={remove} onChange={(e) => setRemove(e.target.checked)} />
        <span>Remove each replay's worktrees when it ends</span>
      </label>
      {error && <div className="rn-error" role="alert">{error}</div>}
      <div className="rn-actions">
        <button type="submit" className="primary" disabled={busy || !ready}>Start backtest</button>
      </div>
    </form>
  );
}
