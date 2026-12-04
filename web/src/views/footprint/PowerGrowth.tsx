// Power and growth (docs/specs/footprint.md section 7.6): on System, Overview. The power state and what it slows, every store against
// its cap, the last sweep and what it trimmed, the models KAgent keeps loaded, and the owner's "Sweep now".
import { useEffect, useState } from "react";
import { api, ApiError } from "../../api";
import "./growth.css";

interface Consumer {
  consumer: string;
  what: string;
  onBattery: string;
  slowed: boolean;
}
interface Store {
  id: string;
  path: string;
  bytes: number;
  cap: number | null;
  over: boolean;
  trims: string;
  never: string;
}
interface Trimmed {
  store: string;
  files: number;
  bytes: number;
}
interface Line {
  store: string;
  why: string;
}
interface Sweep {
  at: number;
  trimmed: Trimmed[];
  skipped: Line[];
  errors: Line[];
}
interface Growth {
  power: { onBattery: boolean; since: number; enabled: boolean; reading: { onBattery: boolean; batteryPresent: boolean; percent: number | null }; consumers: Consumer[] };
  stores: Store[];
  sweep: Sweep | null;
  running: boolean;
  models: { keepAliveMinutes: number; unloadIdle: boolean; tracked: { model: string; base: string; lastUse: number; keepAlive: number }[]; notes: { at: number; model: string; what: string }[] };
}

export function size(bytes: number): string {
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

const time = (unix: number) => new Date(unix * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", hourCycle: "h23" });

export default function PowerGrowth() {
  const [g, setG] = useState<Growth | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const load = async () => {
    try {
      setG(await api.get<Growth>("/api/footprint/growth"));
    } catch {
      setG(null);
    }
  };
  useEffect(() => {
    void load();
  }, []);
  const sweep = async () => {
    setBusy(true);
    setError("");
    try {
      await api.post("/api/footprint/sweep");
      await load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  if (!g) return null;
  const p = g.power;
  const last = g.sweep;
  return (
    <section className="card pg" data-battery={p.onBattery}>
      <h3>Power and growth</h3>
      <div className="pg-power" role="status">
        <span className={`pg-dot pg-dot-${p.onBattery ? "bat" : "ac"}`} />
        <b className="pg-state">{p.onBattery ? `On battery since ${time(p.since)}` : p.reading.batteryPresent ? "On mains" : "No battery: always on mains"}</b>
        {p.reading.percent != null && <span className="sub"> {p.reading.percent} %</span>}
        {p.reading.onBattery && !p.enabled && <span className="sub pg-off"> (battery saver is off: nothing is slowed)</span>}
      </div>
      <ul className="pg-slowed">
        {p.consumers.map((c) => (
          <li key={c.consumer} data-consumer={c.consumer} data-slowed={c.slowed}>
            {c.what}: <span className="sub">{c.slowed ? c.onBattery : "normal"}</span>
          </li>
        ))}
      </ul>
      <h4>Stores</h4>
      <div className="pg-stores">
        {g.stores.map((s) => (
          <div key={s.id} className="pg-store" data-id={s.id} data-over={s.over} title={`${s.path}\ntrimmed: ${s.trims}\nnever: ${s.never}`}>
            <b>{s.id}</b> <span className="sub">{size(s.bytes)}{s.cap != null ? ` of ${size(s.cap)}` : ", no cap"}</span>
            {s.over && <span className="pg-over"> over its cap</span>}
          </div>
        ))}
      </div>
      <h4>Last sweep</h4>
      <div className="pg-last">
        {last ? (
          <>
            <span className="pg-when">{time(last.at)}</span>:{" "}
            <span className="pg-trimmed">{last.trimmed.length ? last.trimmed.map((t) => `${t.store} ${t.files} file(s), ${size(t.bytes)}`).join("; ") : "nothing to trim"}</span>
            {last.skipped.map((s) => <div key={s.store + s.why} className="sub pg-skipped">{s.store}: {s.why}</div>)}
            {last.errors.map((s) => <div key={s.store + s.why} className="hc-error">{s.store}: {s.why}</div>)}
          </>
        ) : (
          <span className="sub pg-never">No sweep has run yet.</span>
        )}
      </div>
      <h4>Local models</h4>
      <div className="pg-models sub">
        {g.models.tracked.length ? g.models.tracked.map((m) => `${m.model} (kept ${m.keepAlive} s after its last use)`).join(", ") : "none kept loaded by KAgent"}. Keep-alive {g.models.keepAliveMinutes} min, {g.models.unloadIdle ? "unloaded after idle" : "not unloaded after idle"}.
        {g.models.notes.slice(-1).map((n) => <span key={n.at} className="pg-note"> Last: {n.model} {n.what}.</span>)}
      </div>
      <div className="pg-actions">
        <button className="pg-sweep" onClick={() => void sweep()} disabled={busy || g.running}>{busy || g.running ? "Sweeping..." : "Sweep now"}</button>
      </div>
      {error && <div className="hc-error" role="alert">{error}</div>}
    </section>
  );
}
