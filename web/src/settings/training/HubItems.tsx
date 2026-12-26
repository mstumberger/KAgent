// The datasets taken from the Hub (datasets.md section 12): each with its files' bars, its state in words, the daemon's error, the rows when it is
// ready, and the buttons the state allows. Remove asks first and names the folder; what was left in place is said after it.
import { useState } from "react";
import { Badge, Confirm, type BadgeTone } from "../ui";
import { downloadsApi } from "../local-models/library-api";
import { bytes, hubApi, type Item, type ItemFile, type ItemState } from "./hub-api";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));

const STATE: Record<ItemState, { label: string; tone: BadgeTone }> = {
  downloading: { label: "Downloading", tone: "accent" },
  preparing: { label: "Preparing the rows", tone: "accent" },
  needsPrepare: { label: "Needs preparing", tone: "warn" },
  ready: { label: "Ready", tone: "ok" },
  failed: { label: "Failed", tone: "bad" },
  cancelled: { label: "Cancelled", tone: "neutral" },
};

function FileBar({ f, onResume }: { f: ItemFile; onResume: (id: string) => void }) {
  const pct = f.size > 0 ? Math.min(100, Math.round((f.doneBytes / f.size) * 100)) : 0;
  const resumable = f.state === "paused" || f.state === "failed";
  return (
    <li className="td-hub-file" data-path={f.path} data-state={f.state}>
      <span className="td-hub-wrap">{f.path}</span>
      {f.kind !== "data" && <Badge tone="neutral">{f.kind === "card" ? "card" : "licence file"}</Badge>}
      <div className="td-hub-bar" role="progressbar" aria-label={`Download of ${f.path}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct}>
        <span style={{ width: `${pct}%` }} />
      </div>
      <span className="hint">
        {bytes(f.doneBytes)} of {bytes(f.size)}
        {f.state !== "done" && f.state !== "downloading" ? `, ${f.state}` : ""}
      </span>
      {resumable && (
        <button onClick={() => onResume(f.downloadId)}>Resume</button>
      )}
    </li>
  );
}

export default function HubItems({ items, onChanged }: { items: Item[]; onChanged: () => void }) {
  const [error, setError] = useState<string | null>(null);
  const [asking, setAsking] = useState<Item | null>(null);
  const [left, setLeft] = useState<{ repo: string; folder: string; paths: string[] } | null>(null);
  const act = (what: Promise<unknown>) => {
    setError(null);
    what
      .then(() => {
        onChanged();
      })
      .catch((e: unknown) => {
        setError(reason(e));
        onChanged();
      });
  };
  const remove = (it: Item) => {
    setAsking(null);
    setError(null);
    hubApi
      .remove(it.key)
      .then((r) => {
        setLeft({ repo: it.repo, folder: it.folder, paths: r.leftInPlace });
        onChanged();
      })
      .catch((e: unknown) => {
        setError(reason(e));
      });
  };
  return (
    <div className="td-hub-items" data-testid="hub-items">
      {items.length > 0 && <h4>Downloaded from the Hub</h4>}
      {error && <p className="ui-inline-bad td-hub-wrap" role="alert" data-testid="hub-item-error">{error}</p>}
      {left && (
        <div className="td-hub-left" data-testid="hub-left">
          <p className="td-hub-wrap">Removed {left.repo}.{left.paths.length > 0 ? " Left in place:" : ""}</p>
          {left.paths.length > 0 && (
            <ul className="tr-list">
              {left.paths.map((p, i) => (
                <li key={i} className="td-hub-wrap">
                  {left.folder}/{p}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
      <ul className="tr-list td-hub-itemlist">
        {items.map((it) => {
          const st = STATE[it.state] ?? { label: it.state, tone: "neutral" as BadgeTone };
          const allDone = it.files.length > 0 && it.files.every((f) => f.state === "done");
          return (
            <li key={it.key} className="td-hub-item" data-key={it.key} data-state={it.state}>
              <div className="td-hub-itemhead">
                <strong className="td-hub-wrap">{it.repo}</strong>
                <span className="hint">
                  {it.revision.slice(0, 12)}, {it.source === "parquet" ? "converted Parquet" : "repository files"}
                </span>
                <Badge tone={st.tone}>{st.label}</Badge>
                {it.state === "ready" && (it.licence ? <Badge tone="ok">{it.licence}</Badge> : <Badge tone="warn">unknown licence</Badge>)}
              </div>
              {it.error && (
                <p className="ui-inline-bad td-hub-wrap" role="alert" data-testid="hub-item-failed">
                  {it.error}
                </p>
              )}
              {it.state === "ready" && (
                <p className="hint td-hub-wrap" data-testid="hub-item-rows">
                  {it.rows ?? 0} rows{it.dropped ? `, ${it.dropped} dropped` : ""}{it.note ? `; ${it.note}` : ""}. It is in the datasets of a new run.
                </p>
              )}
              {it.state !== "ready" && it.note && <p className="hint td-hub-wrap">{it.note}</p>}
              <ul className="tr-list">
                {it.files.map((f) => (
                  <FileBar key={f.path} f={f} onResume={(id) => act(downloadsApi.resume(id))} />
                ))}
              </ul>
              <div className="row">
                {it.state === "downloading" && <button onClick={() => act(hubApi.cancel(it.key))}>Cancel</button>}
                {(it.state === "needsPrepare" || (it.state === "failed" && allDone)) && (
                  <button className="primary" onClick={() => act(hubApi.prepare(it.key))}>
                    Prepare
                  </button>
                )}
                <button className="danger" onClick={() => setAsking(it)}>
                  Remove
                </button>
              </div>
            </li>
          );
        })}
      </ul>
      {asking && (
        <Confirm
          title="Remove this dataset?"
          body={`This deletes the files KAgent wrote for ${asking.repo} in ${asking.folder}, and takes it out of the datasets. Nothing else in that folder is touched.`}
          confirmLabel="Remove"
          danger
          onConfirm={() => remove(asking)}
          onCancel={() => setAsking(null)}
        />
      )}
    </div>
  );
}
