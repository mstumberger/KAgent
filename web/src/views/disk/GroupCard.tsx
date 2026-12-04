// One cleanup group of the Disk page (docs/specs/health.md section 7.5): list on a press, items with checkboxes, the confirm, the result.
import { useEffect, useRef, useState } from "react";
import { api, ApiError } from "../../api";
import { copyText } from "./api";
import { human } from "../health/api";
import { ago, BADGE, stateWord, type CleanupItem, type GroupStatus, type RemoveOutcome } from "./cleanup";
import ConfirmDialog from "./ConfirmDialog";

const msg = (e: unknown) => (e instanceof ApiError ? e.message : String(e));

function Fields({ id, days, setDays, mb, setMb, disabled }: { id: string; days: string; setDays: (v: string) => void; mb: string; setMb: (v: string) => void; disabled: boolean }) {
  const dev = id === "dev";
  const old = id === "old";
  if (!dev && !old && id !== "vms") return null;
  return (
    <span className="cl-fields">
      {(dev || old) && (
        <label>{dev ? "Build folders idle for" : "Not read or changed for"} <input className="cl-days" type="number" min={dev ? 14 : 30} max={3650} value={days} disabled={disabled} onChange={(e) => setDays(e.target.value)} /> days</label>
      )}
      {(old || id === "vms") && (
        <label>Files of at least <input className="cl-mb" type="number" min={50} max={100000} value={mb} disabled={disabled} onChange={(e) => setMb(e.target.value)} /> MB</label>
      )}
    </span>
  );
}

function OwnerCmd({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="hc-cmd">
      <pre>{text}</pre>
      <button className="cl-copy" onClick={() => void copyText(text).then((ok) => { setCopied(ok); window.setTimeout(() => setCopied(false), 1500); })}>{copied ? "Copied" : "Copy"}</button>
    </div>
  );
}

export default function GroupCard({ initial }: { initial: GroupStatus }) {
  const id = initial.id;
  const [st, setSt] = useState<GroupStatus>(initial);
  const [open, setOpen] = useState(false);
  const [ticked, setTicked] = useState<Set<string>>(new Set());
  const [days, setDays] = useState(id === "dev" ? "60" : "365");
  const [mb, setMb] = useState(id === "vms" ? "1024" : "500");
  const [error, setError] = useState("");
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<RemoveOutcome | null>(null);
  const alive = useRef(true);
  const timer = useRef<number | null>(null);
  const stop = () => {
    if (timer.current !== null) window.clearInterval(timer.current);
    timer.current = null;
  };
  const poll = () => {
    stop();
    timer.current = window.setInterval(() => {
      void api.get<GroupStatus>(`/api/disk/cleanup/${id}`).then((s) => {
        if (!alive.current) return;
        setSt(s);
        if (s.phase !== "running") stop();
      });
    }, 600);
  };
  useEffect(() => {
    alive.current = true;
    if (initial.phase === "running") poll();
    return () => {
      alive.current = false;
      stop();
    };
  }, []);

  const list = st.list;
  const running = st.phase === "running";
  const start = async () => {
    setError("");
    setOutcome(null);
    setTicked(new Set());
    const body: Record<string, number> = {};
    if (id === "dev" || id === "old") body.days = Number(days);
    if (id === "old" || id === "vms") body.minMb = Number(mb);
    try {
      await api.post(`/api/disk/cleanup/${id}/list`, body);
      setSt((s) => ({ ...s, phase: "running", error: null }));
      poll();
    } catch (e) {
      setError(msg(e));
    }
  };
  const cancel = () => void api.del(`/api/disk/cleanup/${id}/list`);
  const toggle = (item: CleanupItem) => {
    setTicked((t) => {
      const n = new Set(t);
      if (n.has(item.id)) n.delete(item.id);
      else n.add(item.id);
      return n;
    });
  };
  const picked = (list?.items ?? []).filter((i) => ticked.has(i.id) && i.removable);
  const total = picked.reduce((a, i) => a + i.bytes, 0);
  const remove = async () => {
    setBusy(true);
    try {
      const out = await api.post<RemoveOutcome>(`/api/disk/cleanup/${id}/remove`, { ids: picked.map((i) => i.id), confirm: { count: picked.length, bytes: total } });
      if (!alive.current) return;
      setOutcome(out);
      setSt((s) => ({ ...s, phase: "done", list: out.list }));
      setTicked(new Set());
      setConfirming(false);
    } catch (e) {
      setError(msg(e));
      setConfirming(false);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="card cl-card" data-group={id} data-phase={st.phase}>
      <button className="cl-head" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span className="cl-caret">{open ? "v" : ">"}</span>
        <b className="cl-name">{st.name}</b>
        <span className="cl-state hint">{stateWord(st)}</span>
        {list && !list.unavailable && <span className="cl-total">{human(list.totalBytes)}</span>}
      </button>
      {open && (
        <div className="cl-body">
          <p className="hint cl-blurb">{st.blurb}</p>
          <div className="cl-controls">
            <Fields id={id} days={days} setDays={setDays} mb={mb} setMb={setMb} disabled={running} />
            {running ? <button className="cl-cancel" onClick={cancel}>Cancel</button> : <button className="cl-list" onClick={() => void start()}>{list ? "List again" : "List"}</button>}
          </div>
          {running && <div className="cl-prog" role="status">Listing at low priority, with a time limit...</div>}
          {error && <div className="hc-error cl-error" role="alert">{error}</div>}
          {st.phase === "failed" && st.error && <div className="hc-error cl-error" role="alert">{st.error}</div>}
          {!list && !running && <div className="hc-state cl-never">Not listed yet. Listing only reads; nothing is removed until you tick items and confirm.</div>}
          {list?.unavailable && (
            <div className="cl-na">
              <div className="cl-na-text">{list.unavailable}</div>
              {list.ownerCommands.length > 0 && <div className="hint">Commands you can run yourself (KAgent does not run them):</div>}
              {list.ownerCommands.map((c) => <OwnerCmd key={c.text} text={c.text} />)}
            </div>
          )}
          {list && !list.unavailable && (
            <>
              <div className="hint cl-meta">
                Listed {ago(list.listedAt)}, {(list.tookMs / 1000).toFixed(1)} s.{list.note ? ` ${list.note}.` : ""}{list.partial ? ` Partial: ${list.partialReason}, the sizes are a lower bound.` : ""}
              </div>
              {list.items.length === 0 && <div className="hc-state cl-empty">Nothing found.</div>}
              {list.items.length > 0 && (
                <ul className="cl-items">
                  {list.items.map((i) => (
                    <li key={i.id} className={`cl-row cl-${i.state}`} data-id={i.id}>
                      {id !== "vms" && i.kind !== "volume" && (
                        <input type="checkbox" className="cl-tick" aria-label={`Remove ${i.title}`} checked={ticked.has(i.id)} disabled={!i.removable || busy} title={i.removable ? "" : (i.warning ?? "cannot be removed here")} onChange={() => toggle(i)} />
                      )}
                      <div className="cl-what">
                        <b className="cl-title-text">{i.title}</b>
                        {i.detail && <span className="hint cl-detail"> {i.detail}</span>}
                        {i.warning && <div className="hint cl-warning">{i.warning}</div>}
                        {i.path && <code className="cl-path">{i.path}</code>}
                      </div>
                      <span className="cl-size">{human(i.bytes)}</span>
                      <span className="hint cl-used">{ago(i.lastUsed)}</span>
                      <span className={`cl-badge cl-badge-${i.state}`}>{BADGE[i.state]}</span>
                    </li>
                  ))}
                </ul>
              )}
              {id === "vms" && list.items.length > 0 && <div className="hint cl-vmnote">Nothing here can be removed from KAgent: a virtual machine is too easy to destroy. Remove it in virt-manager, GNOME Boxes or VirtualBox Manager.</div>}
              {id !== "vms" && list.items.length > 0 && (
                <div className="cl-foot">
                  <button className="cl-remove" disabled={picked.length === 0 || busy} onClick={() => setConfirming(true)}>
                    {picked.length === 0 ? "Remove..." : `Remove ${picked.length} ${picked.length === 1 ? "item" : "items"} (${human(total)})...`}
                  </button>
                  <span className="hint">Tick what you want gone; nothing is ticked for you.</span>
                </div>
              )}
            </>
          )}
          {outcome && (
            <div className="cl-result" role="status">
              <div className="cl-result-head">
                Removed {outcome.removed}{outcome.failed > 0 ? `, ${outcome.failed} failed` : ""}. Freed {human(outcome.freedBytes)} (measured again: the group held {human(outcome.before)}, now {human(outcome.after)}).
                {outcome.trashedBytes > 0 ? ` Moved to the trash: ${human(outcome.trashedBytes)}, freed when the trash is emptied.` : ""}
              </div>
              {outcome.results.filter((r) => !r.ok).map((r) => <div key={r.id} className="hc-error cl-item-error" data-id={r.id}>{r.id}: {r.error}</div>)}
              <button className="cl-close" onClick={() => setOutcome(null)}>Close</button>
            </div>
          )}
        </div>
      )}
      {confirming && <ConfirmDialog items={picked} busy={busy} onDo={() => void remove()} onCancel={() => setConfirming(false)} />}
    </section>
  );
}
