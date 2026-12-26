// "Find duplicate model files" (docs/specs/models-folder.md section 7): a read-only search of the models folder. It lists; it removes nothing.
// Every path and reason is shown as plain text (React text nodes), never as markup.
import { useEffect, useRef, useState } from "react";
import { api, ApiError } from "../../api";
import { human } from "../health/api";
import type { DupName, DupStatus } from "./dupes";

function Names({ names }: { names: DupName[] }) {
  return (
    <>
      {names.map((n) => (
        <div key={n.path} className="dp-name">
          <code>{n.path}</code> <span className="cl-badge">{n.own ? "KAgent's" : "another program's"}</span>
        </div>
      ))}
    </>
  );
}

export default function Dupes() {
  const [st, setSt] = useState<DupStatus | null>(null);
  const [error, setError] = useState("");
  const alive = useRef(true);
  const timer = useRef<number | null>(null);
  const stop = () => {
    if (timer.current !== null) window.clearInterval(timer.current);
    timer.current = null;
  };
  const poll = () => {
    stop();
    timer.current = window.setInterval(() => {
      void api.get<DupStatus>("/api/disk/model-dupes").then((s) => {
        if (!alive.current) return;
        setSt(s);
        if (s.phase !== "running") stop();
      }).catch(() => {});
    }, 1000);
  };
  useEffect(() => {
    alive.current = true;
    void api.get<DupStatus>("/api/disk/model-dupes").then((s) => {
      if (!alive.current) return;
      setSt(s);
      if (s.phase === "running") poll();
    }).catch(() => {});
    return () => {
      alive.current = false;
      stop();
    };
  }, []);
  const fail = (e: unknown) => setError(e instanceof ApiError ? e.message : String(e));
  const find = () => {
    setError("");
    api.post<unknown>("/api/disk/model-dupes", {}).then(() => {
      setSt((s) => (s ? { ...s, phase: "running", doneBytes: 0, totalBytes: 0, current: "", result: null } : s));
      poll();
    }).catch(fail);
  };
  const cancel = () => {
    api.del<DupStatus>("/api/disk/model-dupes").then((s) => setSt(s)).catch(fail);
  };
  const running = st?.phase === "running";
  const res = st?.result;
  return (
    <section className="card dp" aria-label="Duplicate model files">
      <h4>Duplicate model files</h4>
      <div className="cl-controls">
        <button className="dp-find" disabled={running} onClick={find}>Find duplicate model files</button>
        {running && <button className="dp-cancel" onClick={cancel}>Cancel</button>}
      </div>
      <div className="hint">KAgent removes nothing here: this only shows what is stored more than once.</div>
      {error && <div className="hc-error" role="alert">{error}</div>}
      {running && st && (
        <div className="dp-progress" role="status">
          <div className="dk-bar"><i style={{ width: `${st.totalBytes > 0 ? Math.min(100, (st.doneBytes / st.totalBytes) * 100) : 0}%` }} /></div>
          <span className="hint">{human(st.doneBytes)} of {human(st.totalBytes)} read</span> <code className="dp-current">{st.current}</code>
        </div>
      )}
      {st?.phase === "failed" && <div className="hc-error" role="alert">{st.error ?? "the search failed"}</div>}
      {res && !running && (
        <div className="dp-result">
          <div className="dp-summary">
            {res.groups.length === 0 ? "No duplicate model files found" : `${res.groups.length} file${res.groups.length === 1 ? "" : "s"} stored more than once, ${human(res.wastedBytes)} stored twice in total`}
            {res.cancelled ? " (stopped early: the list is partial)" : ""}
            <span className="hint"> - {res.files} model files looked at</span>
          </div>
          {res.groups.map((g) => (
            <div key={g.sha256} className="dp-group">
              <b>{human(g.sizeBytes)}</b> <span className="hint">{g.copies.length} copies, {human(g.wastedBytes)} stored twice</span>
              {g.copies.map((c, i) => (
                <div key={i} className="dp-copy"><Names names={c.names} />{c.names.length > 1 && <span className="hint">one file, several names</span>}</div>
              ))}
            </div>
          ))}
          {res.linked.length > 0 && (
            <div className="dp-linked">
              <b>One file, several names</b> <span className="hint">(hard links: stored once, nothing wasted)</span>
              {res.linked.map((l) => (
                <div key={l.names[0].path} className="dp-group"><b>{human(l.sizeBytes)}</b><Names names={l.names} /></div>
              ))}
            </div>
          )}
          {res.skipped.map((s) => (
            <div key={s.path} className="dp-skipped"><b>Not searched:</b> <code>{s.path}</code> <span>{s.reason}</span></div>
          ))}
          {res.notes.map((n, i) => <div key={i} className="hint dp-note">{n}</div>)}
        </div>
      )}
    </section>
  );
}
