// The Disk tab of System (docs/specs/health.md section 7): file systems, a usage view of the home folder, and what can be freed.
// Nothing here deletes a file: the cleanup is the health feature's cards (each asks first).
import { useEffect, useRef, useState } from "react";
import { api, ApiError } from "../api";
import CauseCard from "./health/CauseCard";
import { human, type Report } from "./health/api";
import { copyText, rel, type DiskState, type Item, type Node, type ScanStatus, type Usage } from "./disk/api";
import Cleanup from "./disk/Cleanup";
import Treemap from "./disk/Treemap";
import "./disk/disk.css";
import "./health/health.css";

const FREE_PREFIXES = ["disk:", "ram:", "kagent:"];

function Row({ item, root }: { item: Item; root: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <li data-path={item.path}>
      <code>{rel(item.path, root)}</code>
      <b>{human(item.bytes)}</b>
      <span className="dk-acts">
        <button className="dk-open" onClick={() => void api.post("/api/disk/open", { path: item.path })}>Open in the file manager</button>
        <button
          className="dk-copy"
          onClick={() => {
            void copyText(item.path).then((ok) => {
              setCopied(ok);
              window.setTimeout(() => setCopied(false), 1500);
            });
          }}
        >
          {copied ? "Copied" : "Copy path"}
        </button>
      </span>
    </li>
  );
}

function Result({ usage }: { usage: Usage }) {
  const [trail, setTrail] = useState<Node[]>([usage.tree]);
  const [picked, setPicked] = useState<Node | null>(null);
  const [copied, setCopied] = useState(false);
  const here = trail[trail.length - 1];
  const top = trail.length > 1 ? trail[1].name : null;
  const sel = picked ?? here;
  return (
    <>
      <div className="dk-crumbs" aria-label="Folder">
        {trail.map((n, i) => (
          <button key={n.path} className="dk-crumb" disabled={i === trail.length - 1} onClick={() => { setTrail(trail.slice(0, i + 1)); setPicked(null); }}>
            {i === 0 ? usage.root : n.name}
          </button>
        ))}
        <span className="hint dk-total">{human(here.bytes)} in {here.files.toLocaleString()} items</span>
      </div>
      <Treemap node={here} top={top} picked={picked?.path ?? ""} onZoom={(n) => { setTrail([...trail, n]); setPicked(null); }} onPick={setPicked} />
      <div className="dk-sel">
        <code className="dk-selpath">{sel.path}</code>
        <b>{human(sel.bytes)}</b>
        <button className="dk-open" onClick={() => void api.post("/api/disk/open", { path: sel.path })}>Open in the file manager</button>
        <button className="dk-copy" onClick={() => void copyText(sel.path).then((ok) => { setCopied(ok); window.setTimeout(() => setCopied(false), 1500); })}>{copied ? "Copied" : "Copy path"}</button>
      </div>
      <div className="dk-lists">
        <section className="card dk-list dk-dirs">
          <h3>Largest folders</h3>
          <ul>{usage.topDirs.map((i) => <Row key={i.path} item={i} root={usage.root} />)}</ul>
        </section>
        <section className="card dk-list dk-files">
          <h3>Largest files</h3>
          <ul>{usage.topFiles.map((i) => <Row key={i.path} item={i} root={usage.root} />)}</ul>
        </section>
      </div>
      <div className="hint dk-note">
        Sizes are what the files use on disk. {usage.partial ? "Partial: time limit (or cancelled), the sizes are a lower bound. " : ""}
        {usage.unreadable > 0 ? `${usage.unreadable} folders could not be read. ` : ""}
        {usage.skippedCount > 0 ? `Skipped: ${usage.skippedCount} (another file system, another user's, or a virtual one). ` : ""}
        Took {(usage.tookMs / 1000).toFixed(1)} s, {usage.entries.toLocaleString()} entries. Nothing is deleted from this view.
      </div>
    </>
  );
}

function Free() {
  const [report, setReport] = useState<Report | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [busy, setBusy] = useState(false);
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
  const find = async () => {
    setBusy(true);
    setError("");
    try {
      const r = await api.post<{ report: Report }>("/api/health/scan");
      if (alive.current) setReport(r.report);
    } catch (e) {
      if (alive.current) setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      if (alive.current) setBusy(false);
    }
  };
  useEffect(() => {
    alive.current = true;
    void load();
    return () => {
      alive.current = false;
    };
  }, []);
  const causes = (report?.causes ?? []).filter((c) => FREE_PREFIXES.some((p) => c.id.startsWith(p)) && c.bytes > 0);
  const total = causes.reduce((a, c) => a + c.bytes, 0);
  return (
    <section className="dk-free" aria-label="What can be freed">
      <div className="hc-bar">
        <h3>What can be freed</h3>
        <button className="dk-find" disabled={busy} onClick={() => void find()}>{busy ? "Looking..." : report ? "Look again" : "Find what can be freed"}</button>
      </div>
      {error && <div className="hc-error" role="alert">{error}</div>}
      {loaded && !report && !busy && <div className="card hc-state dk-free-never">Nothing was looked at yet. This runs the health check, which only reads, and lists what it found with the size of each group.</div>}
      {report && causes.length === 0 && !busy && <div className="card hc-state dk-free-none">Nothing to free that the health check can name.</div>}
      {causes.length > 0 && <div className="hint dk-free-total">{human(total)} in {causes.length} groups. Each group asks before anything is removed, and what can go to the trash does.</div>}
      {causes.map((c) => <CauseCard key={c.id} cause={c} onFixed={() => void load()} />)}
    </section>
  );
}

export default function Disk() {
  const [state, setState] = useState<DiskState | null>(null);
  const [error, setError] = useState("");
  const alive = useRef(true);
  const poll = useRef<number | null>(null);

  const load = async () => {
    try {
      const s = await api.get<DiskState>("/api/disk");
      if (alive.current) setState(s);
    } catch (e) {
      if (alive.current) setError(e instanceof ApiError ? e.message : String(e));
    }
  };
  const stopPoll = () => {
    if (poll.current !== null) window.clearInterval(poll.current);
    poll.current = null;
  };
  const watch = () => {
    stopPoll();
    poll.current = window.setInterval(() => {
      void api.get<ScanStatus>("/api/disk/scan").then((scan) => {
        if (!alive.current) return;
        setState((s) => (s ? { ...s, scan } : s));
        if (scan.phase !== "running") {
          stopPoll();
          void load();
        }
      });
    }, 700);
  };
  useEffect(() => {
    alive.current = true;
    void load();
    return () => {
      alive.current = false;
      stopPoll();
    };
  }, []);
  useEffect(() => {
    if (state?.scan.phase === "running" && poll.current === null) watch();
  }, [state?.scan.phase]);

  const scan = async () => {
    setError("");
    try {
      await api.post("/api/disk/scan", {});
      setState((s) => (s ? { ...s, scan: { ...s.scan, phase: "running", entries: 0, bytes: 0, current: "", error: null } } : s));
      watch();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  };
  const cancel = () => void api.del("/api/disk/scan");

  if (!state) return <div className="dk">{error ? <div className="hc-error" role="alert">{error}</div> : <span className="hint">loading...</span>}</div>;
  const s = state.scan;
  const usage = s.result;
  return (
    <div className="dk" aria-busy={s.phase === "running"}>
      <section className="card dk-fs">
        <h3>File systems</h3>
        {state.unavailable && <div className="hint">Not available here: {state.unavailable}</div>}
        {state.filesystems?.map((f) => (
          <div key={f.mount} className="dk-fs-row" data-mount={f.mount}>
            <span><b>{f.mount}</b> <span className="hint">{f.fstype}</span></span>
            <span className={`dk-bar${f.usedPct >= 95 ? " dk-full" : f.usedPct >= 85 ? " dk-warm" : ""}`} role="img" aria-label={`${f.usedPct}% used`}><i style={{ width: `${Math.min(100, f.usedPct)}%` }} /></span>
            <span className="dk-fs-text">{human(f.used)} of {human(f.size)}, {human(f.avail)} free ({f.usedPct}%)</span>
          </div>
        ))}
        {state.filesystems?.length === 0 && <div className="hint">No disk file system is mounted.</div>}
      </section>
      <div className="hc-bar">
        <span className="hint dk-home">{usage ? `Scanned ${usage.root}` : `Home folder: ${state.home}`}</span>
        {s.phase === "running" ? (
          <button className="dk-cancel" onClick={cancel}>Cancel</button>
        ) : (
          <button className="primary dk-scan" onClick={() => void scan()}>{usage ? "Scan again" : "Scan the home folder"}</button>
        )}
      </div>
      {error && <div className="hc-error" role="alert">{error}</div>}
      {s.phase === "running" && (
        <div className="card dk-prog" role="status">
          Scanning at low priority: {s.entries.toLocaleString()} entries, {human(s.bytes)} so far. <span className="hint">{s.current}</span>
        </div>
      )}
      {s.phase === "failed" && <div className="card dk-error" role="alert">The scan failed: {s.error}</div>}
      {s.phase === "idle" && !usage && <div className="card hc-state dk-never">Nothing was scanned yet. The scan only reads: it adds up what the files in your home folder use, at low priority, with a time limit. It does not cross into other disks and does not follow links.</div>}
      {usage && <Result key={`${usage.root}-${usage.tookMs}`} usage={usage} />}
      <Free />
      <Cleanup />
    </div>
  );
}
