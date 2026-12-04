// What the daemon costs against its budgets, and the unit that can be updated (docs/specs/footprint.md). On System, Overview.
import { useEffect, useState } from "react";
import { api, ApiError } from "../api";
import PowerGrowth from "./footprint/PowerGrowth";

interface Check {
  name: string;
  value: number;
  limit: number;
  unit: string;
  ok: boolean;
}
interface Report {
  build: string;
  daemon: { cpuSecs: number; childrenCpuSecs: number; rssKb: number; threads: number; openFiles: number; uptimeSecs: number };
  spawns: { lastHour: Record<string, number> };
  checks: Check[];
  idle: boolean;
}
interface Unit {
  installed: boolean;
  path: string;
  wouldAdd: string[];
  canUpdate: boolean;
  note: string;
}

export default function Footprint() {
  const [r, setR] = useState<Report | null>(null);
  const [unit, setUnit] = useState<Unit | null>(null);
  const [error, setError] = useState("");
  const [done, setDone] = useState("");
  const load = async () => {
    try {
      const [report, installed] = await Promise.all([api.get<Report>("/api/footprint"), api.get<Unit>("/api/footprint/unit")]);
      setUnit(installed);
      setR(report);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  };
  useEffect(() => {
    void load();
  }, []);
  const update = async () => {
    setError("");
    try {
      const out = await api.post<{ added: string[]; status: Unit; note: string }>("/api/footprint/unit");
      setUnit(out.status);
      setDone(`Added ${out.added.join(", ")}. ${out.note}.`);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  };
  if (!r) return error ? <div className="hc-error" role="alert">{error}</div> : null;
  const helpers = Object.entries(r.spawns.lastHour).sort((a, b) => b[1] - a[1]).slice(0, 4).map(([k, n]) => `${k} ${n}`).join(", ");
  return (
    <>
    <section className="card footprint">
      <h3>What KAgent costs</h3>
      <div className="hint">
        {(r.daemon.rssKb / 1024).toFixed(0)} MB, {r.daemon.threads} threads, {r.daemon.openFiles} open files, {r.daemon.cpuSecs.toFixed(1)} s of CPU in {(r.daemon.uptimeSecs / 60).toFixed(0)} min ({r.build} build).
        Programs started in the last hour: {helpers || "none"}.
      </div>
      {r.checks.map((c) => (
        <div key={c.name} className={`check check-${c.ok ? "ok" : "bad"} fp-row`} data-ok={c.ok}>
          <span className="dotc" /> <b>{c.name}</b>{" "}
          <span className="sub">{c.value.toFixed(1)} of {c.limit} {c.unit}</span>
        </div>
      ))}
      {unit?.installed && (
        <div className="fp-unit">
          <div className="hint">{unit.note}</div>
          {unit.canUpdate && (
            <>
              <pre className="fp-lines"><code>{unit.wouldAdd.join("\n")}</code></pre>
              <button className="fp-update" onClick={() => void update()}>Update the unit</button>
            </>
          )}
        </div>
      )}
      {done && <div className="hint fp-done" role="status">{done}</div>}
      {error && <div className="hc-error" role="alert">{error}</div>}
    </section>
    <PowerGrowth />
    </>
  );
}
