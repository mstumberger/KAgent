// One comparison (workflows.md section 22): the facts side by side, the diff of each candidate, Keep, Stop and cleanup. "Show which model" is off
// until the owner switches it on, so he can judge blind too; the answer carries the mapping only then.
import { useCallback, useEffect, useRef, useState } from "react";
import { useStore } from "../../../store";
import { errorMessage, type PendingCheck } from "../api";
import { Confirm } from "../../../settings/ui";
import { argvText } from "../Checks";
import ChangesTab from "../ChangesTab";
import { compareApi, STATE_WORD, type Comparison } from "./api";
import Table from "./Table";

function Pending({ pending, busy, onApprove }: { pending: PendingCheck[]; busy: boolean; onApprove: () => void }) {
  return (
    <section className="rn-checks-card" aria-label="Check commands to approve" role="region">
      <h3>Approve the check commands</h3>
      <p>
        These commands will run after each round of every candidate, as you, <strong>without a sandbox</strong>. You approve them once for this project;
        nothing has started yet and no worktree exists.
      </p>
      <ol className="rn-checks-list">
        {pending.map((p) => (
          <li key={p.hash} className="rn-check-pending" data-check={p.name}>
            <strong>{p.name}</strong> <span className="rn-none">({p.required ? "required" : "informational"}, {p.timeout} s)</span>
            <pre className="rn-check-argv" aria-label={`Command of ${p.name}`}>{argvText(p.argv)}</pre>
          </li>
        ))}
      </ol>
      <div className="rn-actions">
        <button type="button" className="primary" disabled={busy} onClick={onApprove}>Approve and start</button>
      </div>
    </section>
  );
}

export default function CompareView({ id, onDeleted }: { id: string; onDeleted?: (id: string) => void }) {
  const s = useStore();
  const [c, setC] = useState<Comparison | null>(null);
  const [reveal, setReveal] = useState(false);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [shown, setShown] = useState<string | null>(null);
  const live = useRef({ id, reveal });
  live.current = { id, reveal };
  const read = useCallback(() => {
    const { id: want, reveal: r } = live.current;
    compareApi.get(want, r).then(
      (x) => live.current.id === want && live.current.reveal === r && (setC(x), setError("")),
      (e) => live.current.id === want && setError(errorMessage(e)),
    );
  }, []);
  // Read again when the id or the switch changes, and a moment after any run changed (a candidate is a run).
  useEffect(() => {
    setC(null);
    setShown(null);
    setNote("");
  }, [id]);
  useEffect(() => {
    const t = setTimeout(read, 60);
    return () => {
      clearTimeout(t);
    };
  }, [id, reveal, s.runsTick, read]);
  const act = (f: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(true);
    f().then(
      () => (setError(""), read()),
      (e) => setError(errorMessage(e)),
    ).finally(() => setBusy(false));
  };
  if (!c) return <div className="rn-empty">{error ? <div className="rn-error" role="alert">{error}</div> : <p className="rn-none">Loading the comparison.</p>}</div>;
  const open = c.state === "running" || c.state === "awaiting_checks";
  const withRun = c.candidates.filter((k) => k.run);
  const cur = c.candidates.find((k) => k.label === shown);
  return (
    <div className="cmp" data-comparison={c.id}>
      <div className="rn-run-head">
        <h2>{c.title}</h2>
        <span className="rn-state-badge" data-state={c.state}>{STATE_WORD[c.state]}</span>
        <span className="rn-none">{c.workflow}, from <code>{c.base.sha.slice(0, 8)}</code> on {c.base.branch}{c.base.dirty ? " (the project had uncommitted changes: the candidates started without them)" : ""}</span>
      </div>
      {error && <div className="rn-error" role="alert">{error}</div>}
      {c.reason && <p className="rn-none">{c.reason}</p>}
      <p className="rn-none">One limit for each candidate: {Object.entries(c.budget).map(([k, v]) => `${k} ${v}`).join(", ") || "from the workflow"}. The reviewer is the same for all and is not told who made which.</p>
      <div className="rn-actions">
        <label className="cmp-switch">
          <input type="checkbox" role="switch" aria-checked={reveal} checked={reveal} onChange={(e) => setReveal(e.target.checked)} />
          <span>Show which model</span>
        </label>
        {open && <button type="button" className="danger" disabled={busy} onClick={() => act(() => compareApi.stop(c.id))}>Stop all candidates</button>}
        {!open && <button type="button" className="danger" disabled={busy} onClick={() => setDeleting(true)}>Delete this comparison</button>}
        {c.halted && <button type="button" className="primary" disabled={busy} onClick={() => act(() => compareApi.resume(c.id))}>Continue</button>}
      </div>
      {c.state === "awaiting_checks" && <Pending pending={c.pendingChecks} busy={busy} onApprove={() => act(() => compareApi.approve(c.id, c.pendingChecks.map((p) => p.hash)))} />}
      <Table cs={c.candidates} reveal={reveal} kept={c.kept} />
      <h3>Changes and Keep</h3>
      <p className="rn-none">Keep is a mark and nothing else: KAgent merges nothing and deletes no branch. The branches stay for you to merge, push or delete.</p>
      <div className="rn-actions cmp-pick" role="group" aria-label="Candidates">
        {withRun.map((k) => (
          <span key={k.label} className="cmp-pickrow" data-pick={k.label}>
            <button type="button" aria-pressed={shown === k.label} onClick={() => setShown(shown === k.label ? null : k.label)}>Changes of {k.label}</button>
            <button type="button" aria-pressed={c.kept === k.label} aria-label={c.kept === k.label ? `Kept: ${k.label}` : `Keep ${k.label}`} disabled={busy} onClick={() => act(() => compareApi.keep(c.id, c.kept === k.label ? null : k.label))}>
              {c.kept === k.label ? "Kept" : "Keep"} {k.label}
            </button>
          </span>
        ))}
        {withRun.length > 0 && (
          <button
            type="button"
            disabled={busy || open}
            onClick={() =>
              act(() =>
                compareApi.cleanup(c.id).then((r) => setNote(`Removed ${r.removed.length} worktree${r.removed.length === 1 ? "" : "s"}${r.kept.length > 0 ? `, kept ${r.kept.length}: ${r.kept.map((k) => `${k.label} (${k.why})`).join("; ")}` : ""}. No branch was deleted.`)),
              )
            }
          >
            Remove the other worktrees
          </button>
        )}
      </div>
      {note && <p className="rn-none" role="status" data-cleanup-note>{note}</p>}
      {deleting && (
        <Confirm
          title="Delete this comparison?"
          body="The record goes: the facts side by side and which worker made which candidate. The candidates' runs, worktrees and branches stay as they are."
          confirmLabel="Delete"
          danger
          onCancel={() => setDeleting(false)}
          onConfirm={() => {
            setDeleting(false);
            act(() => compareApi.remove(c.id).then(() => onDeleted?.(c.id)));
          }}
        />
      )}
      {cur?.run && <ChangesTab key={cur.run} runId={cur.run} task="T1" stamp={`${c.createdAt}${cur.rounds}${cur.taskState}`} />}
    </div>
  );
}
