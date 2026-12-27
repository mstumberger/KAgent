// Move from the old folder (models-folder.md sections 8.1 and 9): "Look what would move" shows the plan, Start moves the files the
// owner saw, the page polls the run every 2 s while it runs, Cancel stops after the file being moved. Paths, file names and
// reasons come from the daemon and from disk: they are shown as plain text only.
import { useEffect, useRef, useState } from "react";
import { ApiError } from "../../api";
import { Badge } from "../ui";
import { size } from "./api";
import { bytes, moveApi, type MoveFile, type MovePlan, type MoveRun } from "./folder-api";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));
const SHOWN = 200;
const POLL_MS = 2000;
const SENTENCE: Record<string, string> = {
  running: "Moving",
  done: "The Move ended",
  cancelled: "The Move was cancelled",
  stopped: "The Move stopped",
  failed: "The Move failed",
  interrupted: "The Move was interrupted (KAgent stopped); the next start put every file right",
};

function Path({ p }: { p: string }) {
  return <code className="lm-longpath">{p}</code>;
}

function PlanView({ plan }: { plan: MovePlan }) {
  const rest = plan.files.length - SHOWN;
  return (
    <div className="lm-move-plan" data-plan={plan.planId ?? ""}>
      <p>
        <span data-move-count>{plan.files.length}</span> files, {bytes(plan.totalBytes)} in all
        {plan.copyBytes > 0 ? `; ${bytes(plan.copyBytes)} are copied to another disk (${size(plan.neededMb)} needed, ${plan.freeMb != null ? `${size(plan.freeMb)} free` : "free space unknown"})` : "; no byte is copied, the files are renamed"}.
      </p>
      {plan.previous && (
        <p className="hint">
          The folder before: <Path p={plan.previous.path} /> {plan.previous.state !== "ready" && <span>({plan.previous.message ?? plan.previous.state}; it is not read)</span>}
        </p>
      )}
      {!plan.enoughRoom && (
        <p className="lm-error" role="alert" data-move-room>
          Not enough room on the folder&apos;s disk: {size(plan.neededMb)} needed{plan.freeMb != null ? `, ${size(plan.freeMb)} free` : ""}. Nothing moves.
        </p>
      )}
      {plan.stopsRouter && <p className="hint">The llama.cpp router is running: it stops while the files move, and starts again after if it is set to start with KAgent.</p>}
      {plan.files.length > 0 && (
        <ul className="lm-move-files" aria-label="Files to move">
          {plan.files.slice(0, SHOWN).map((f: MoveFile) => (
            <li key={f.from} data-how={f.how}>
              <Path p={f.from} /> {"->"} <Path p={f.to} /> <span className="hint">{bytes(f.sizeBytes)}, {f.how === "rename" ? "rename" : "copy"}</span>
            </li>
          ))}
          {rest > 0 && <li className="hint">and {rest} more</li>}
        </ul>
      )}
      {plan.skipped.length > 0 && (
        <>
          <p className="hint">Not moved ({plan.skipped.length}):</p>
          <ul className="lm-move-skipped" aria-label="Files that are not moved">
            {plan.skipped.slice(0, SHOWN).map((s) => (
              <li key={s.path}>
                <Path p={s.path} /> <span className="hint">{s.why}</span>
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  );
}

export function RunView({ run, onCancel, busy }: { run: MoveRun; onCancel: () => void; busy: boolean }) {
  const moved = run.files.filter((f) => f.state === "recorded");
  const kept = run.files.filter((f) => f.state !== "recorded");
  const running = run.state === "running";
  const tone = run.state === "done" ? "ok" : running ? "accent" : "warn";
  return (
    <div className="lm-move-run" data-run-state={run.state} aria-label="The Move">
      <p>
        <Badge tone={tone}>{SENTENCE[run.state] ?? run.state}</Badge>{" "}
        <span data-move-result>
          {moved.length} moved, {kept.length} not moved
        </span>
        {run.movedBytes != null && <span className="hint"> ({bytes(run.movedBytes)} so far)</span>}
      </p>
      {run.error && (
        <p className="lm-error" role="alert">
          {run.error}
        </p>
      )}
      {running && run.current && (
        <p className="hint">
          Now: <Path p={run.current.from} /> ({bytes(run.current.sizeBytes)})
        </p>
      )}
      {running && (
        <button type="button" disabled={busy} onClick={onCancel}>
          Cancel
        </button>
      )}
      <ul className="lm-move-files" aria-label="The files of the Move">
        {run.files.slice(0, SHOWN).map((f) => (
          <li key={f.from} data-file-state={f.state}>
            <Path p={f.from} /> <span className="hint">{f.state}{f.why ? `: ${f.why}` : ""}</span>
          </li>
        ))}
        {run.files.length > SHOWN && <li className="hint">and {run.files.length - SHOWN} more</li>}
      </ul>
    </div>
  );
}

export default function MoveCard({ ready, tick, onDone }: { ready: boolean; tick: unknown; onDone: () => void }) {
  const [plan, setPlan] = useState<MovePlan | null>(null);
  const [run, setRun] = useState<MoveRun | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [stale, setStale] = useState(false);
  const [said, setSaid] = useState<string | null>(null);
  const was = useRef<string | undefined>(undefined);
  // The Move this card started and has not yet told the end of.
  const started = useRef<string | null>(null);

  // The last Move, when the card opens and when the page reads again.
  useEffect(() => {
    let open = true;
    moveApi
      .status()
      .then((r) => {
        if (open) setRun(r.run);
      })
      .catch(() => {});
    return () => {
      open = false;
    };
  }, [tick]);

  // While a Move runs: its status every 2 s. The timer goes when the run ends or the card goes.
  const running = run?.state === "running";
  useEffect(() => {
    if (!running) return;
    let open = true;
    const timer = setInterval(() => {
      moveApi
        .status()
        .then((r) => {
          if (open) setRun(r.run);
        })
        .catch(() => {});
    }, POLL_MS);
    return () => {
      open = false;
      clearInterval(timer);
    };
  }, [running]);

  // The end of a run: the library and the folder are read again once. A Move started here may have ended before the first status read.
  useEffect(() => {
    if (run && run.state !== "running" && (was.current === "running" || started.current === run.id)) {
      started.current = null;
      onDone();
    }
    was.current = run?.state;
  }, [run, onDone]);

  const look = () => {
    setBusy(true);
    setError(null);
    setStale(false);
    setSaid(null);
    setPlan(null);
    moveApi
      .plan()
      .then((p) => {
        setPlan(p);
        if (p.run) setRun(p.run);
      })
      .catch((e) => setError(reason(e)))
      .finally(() => setBusy(false));
  };

  const start = () => {
    if (!plan?.planId) return;
    setBusy(true);
    setError(null);
    moveApi
      .start(plan.planId)
      .then(async ({ id }) => {
        setPlan(null);
        setSaid(null);
        started.current = id;
        const r = await moveApi.status().catch(() => ({ run: null }));
        // The journal may still be the last run's for a moment: the page shows the new run as running until the status says so.
        setRun(r.run && r.run.id === id ? r.run : { id, state: "running", error: null, files: [] });
      })
      .catch((e) => {
        setError(reason(e));
        setStale(e instanceof ApiError && e.status === 409);
        setPlan(null);
      })
      .finally(() => setBusy(false));
  };

  const cancel = () => {
    setBusy(true);
    moveApi
      .cancel()
      .then(() => setSaid("Cancel was sent: the Move stops after the file it is moving."))
      .catch((e) => setError(reason(e)))
      .finally(() => setBusy(false));
  };

  const canStart = !busy && !!plan && !!plan.planId && plan.busy === null && plan.enoughRoom && plan.files.length > 0 && !running;
  return (
    <div className="lm-move" aria-label="Move from the old folder">
      <h4>Move from the old folder</h4>
      <p className="hint">
        Files KAgent downloaded before (outside <code>kagent/</code> of this folder, or in the folder you used before) are not loaded until they are moved here. Nothing moves until you press Start; a file is removed from the old place only after the copy is proven the same.
      </p>
      <div className="lm-actions">
        <button type="button" disabled={busy || running || !ready} title={ready ? undefined : "The folder is not available"} onClick={look}>
          Look what would move
        </button>
        {plan && (
          <button type="button" className="primary" disabled={!canStart} onClick={start}>
            Start
          </button>
        )}
        {stale && (
          <button type="button" disabled={busy} onClick={look}>
            Look again
          </button>
        )}
      </div>
      {error && (
        <p className="lm-error" role="alert" data-move-error>
          {error}
        </p>
      )}
      {said && <p className="hint">{said}</p>}
      {plan && plan.busy && (
        <p className="hint" data-move-busy>
          {plan.busy}
        </p>
      )}
      {plan && <PlanView plan={plan} />}
      {run && <RunView run={run} onCancel={cancel} busy={busy} />}
    </div>
  );
}
