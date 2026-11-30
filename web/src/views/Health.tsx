// Health check (docs/specs/health.md section 5): what crashes and fills this machine, by cause. The tab "Health check" of System.
import { useEffect, useRef, useState } from "react";
import { api, ApiError } from "../api";
import CauseCard from "./health/CauseCard";
import WeeklyCard from "./health/WeeklyCard";
import { clock, type Report } from "./health/api";
import "./health/health.css";

export default function Health() {
  const [report, setReport] = useState<Report | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [error, setError] = useState("");
  const alive = useRef(true);

  const load = async () => {
    try {
      const r = await api.get<{ report: Report | null }>("/api/health");
      if (alive.current) setReport(r.report);
    } catch (e) {
      if (alive.current) setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      if (alive.current) setLoaded(true);
    }
  };
  const scan = async () => {
    setScanning(true);
    setError("");
    try {
      const r = await api.post<{ report: Report }>("/api/health/scan");
      if (alive.current) setReport(r.report);
    } catch (e) {
      if (alive.current) setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      if (alive.current) setScanning(false);
    }
  };
  useEffect(() => {
    alive.current = true;
    void load();
    return () => {
      alive.current = false;
    };
  }, []);

  return (
    <div className="hc" aria-busy={scanning}>
      <div className="hc-bar">
        <span className="hint hc-last">
          {report ? `Last scan ${clock(report.scannedAt)}, took ${(report.tookMs / 1000).toFixed(1)} s` : loaded ? "Not scanned yet" : "loading..."}
        </span>
        <button className="primary hc-scan" disabled={scanning} onClick={() => void scan()}>
          {scanning ? "Scanning..." : report ? "Scan again" : "Scan"}
        </button>
      </div>
      <WeeklyCard />
      {error && <div className="hc-error" role="alert">{error}</div>}
      {scanning && <div className="card hc-state hc-scanning">Scanning: it reads the crash log, the journals, the disk and the memory, and takes a few seconds. Nothing is changed.</div>}
      {!scanning && loaded && !report && <div className="card hc-state hc-never">Nothing was scanned yet. A scan only reads: it finds what crashes and what fills the disk and the memory, and explains it by cause.</div>}
      {!scanning && report && report.causes.length === 0 && <div className="card hc-state hc-clean">Nothing to fix: no cause crossed its threshold in the areas that could be read.</div>}
      {report?.causes.map((c) => (
        <CauseCard key={c.id} cause={c} onFixed={() => void load()} />
      ))}
      {report && report.unavailable.length > 0 && (
        <section className="card hc-unavailable">
          <h3>Not available here</h3>
          <ul>
            {report.unavailable.map((u) => (
              <li key={u.area}>
                <b>{u.area}</b>: {u.reason} <code>{u.command}</code>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}
