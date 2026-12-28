// One backtest (workflows.md section 32.5): its state and what it waits for, its items, Stop and Continue, the check commands to approve,
// and the facts side by side. It is read again whenever a run changed (a replay is a run).
import { useCallback, useEffect, useRef, useState } from "react";
import { useStore } from "../../../store";
import { argvText } from "../Checks";
import { errorMessage } from "../api";
import { backtestApi, STATE_WORD, variantWords, type Backtest, type Detail } from "./api";
import Table from "./Table";

function waiting(b: Backtest): string {
  if (b.state !== "waiting_disk" || !b.disk) return b.reason;
  const free = b.disk.freeGb === null ? "the free space could not be read" : `${b.disk.freeGb} GB are free`;
  return `The next replay needs ${b.disk.needGb} GB of free space and ${free}. Free some space, then Continue.`;
}

export default function View({ id, onRun }: { id: string; onRun: (run: string) => void }) {
  const s = useStore();
  const [detail, setDetail] = useState<Detail | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const live = useRef(id);
  live.current = id;
  const read = useCallback(() => {
    const want = live.current;
    backtestApi.get(want).then(
      (d) => live.current === want && (setDetail(d), setError("")),
      (e) => live.current === want && setError(errorMessage(e)),
    );
  }, []);
  useEffect(() => {
    const t = setTimeout(read, 120);
    return () => {
      clearTimeout(t);
    };
  }, [id, s.runsTick, read]);
  const act = (f: () => Promise<Detail>) => {
    if (busy) return;
    setBusy(true);
    f().then(
      (d) => (setDetail(d), setError("")),
      (e) => setError(errorMessage(e)),
    ).finally(() => setBusy(false));
  };
  if (!detail || detail.backtest.id !== id) return error ? <div className="rn-error" role="alert">{error}</div> : <p className="rn-none">Loading the backtest.</p>;
  const b = detail.backtest;
  const open = b.state !== "done" && b.state !== "stopped";
  const why = waiting(b);
  return (
    <div className="cmp" data-backtest={b.id}>
      <div className="rn-run-head">
        <h3>{b.set}, revision {b.revision}</h3>
        <span className="rn-state-badge" data-state={b.state}>{STATE_WORD[b.state]}</span>
        <span className="rn-none">{variantWords(b.variant)}</span>
      </div>
      {error && <div className="rn-error" role="alert">{error}</div>}
      {why && <p className="rn-none" role="status">{why}</p>}
      {b.setDeleted && <p className="rn-none" data-set-deleted>Its set was deleted. What this backtest recorded stays.</p>}
      <div className="rn-actions">
        {(b.state === "halted" || b.state === "waiting_disk") && <button type="button" className="primary" disabled={busy} onClick={() => act(() => backtestApi.resume(b.id))}>Continue</button>}
        {open && <button type="button" className="danger" disabled={busy} onClick={() => act(() => backtestApi.stop(b.id))}>Stop backtest</button>}
      </div>
      {b.state === "awaiting_checks" && (
        <section className="rn-checks-card" aria-label="Check commands to approve" role="region">
          <h3>Approve the check commands</h3>
          <p>These commands run after each round of the next replay, as you. Nothing of it has started yet.</p>
          <ol className="rn-checks-list">
            {b.pendingChecks.map((p) => (
              <li key={p.hash} className="rn-check-pending" data-check={p.name}>
                <strong>{p.name}</strong>
                <pre className="rn-check-argv" aria-label={`Command of ${p.name}`}>{argvText(p.argv)}</pre>
              </li>
            ))}
          </ol>
          <button type="button" className="primary" disabled={busy} onClick={() => act(() => backtestApi.approve(b.id, b.pendingChecks.map((p) => p.hash)))}>Approve and start</button>
        </section>
      )}
      <ol className="bt-items" aria-label="Replays">
        {b.items.map((i) => (
          <li key={i.source} data-item={i.source} data-state={i.state}>
            <button type="button" className="bt-link" onClick={() => onRun(i.source)}>{detail.titles[i.source] ?? i.source}</button>: {i.state}
            {i.replay && <> <button type="button" className="bt-link" onClick={() => onRun(i.replay!)}>Open the replay</button></>}
            {i.why && <div className="rn-none">{i.why}</div>}
            {i.kept.map((k) => (
              <div key={k} className="rn-none">A worktree was kept: {k}</div>
            ))}
          </li>
        ))}
      </ol>
      <Table detail={detail} onRun={onRun} />
    </div>
  );
}
