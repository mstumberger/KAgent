// The runs started from this conversation, as cards after its messages (flows.md section 1.5). The list is read again whenever the
// daemon says a run changed (`runUpdated`). The goal, the title and the workflow's name are text, never markup.
import { useEffect, useState } from "react";
import { patch, useStore } from "../../store";
import { errorMessage, runsApi, type RunRow } from "../../views/runs/api";
import { runWord } from "../../views/runs/model";
import "./flows.css";

const ENDED = new Set(["done", "stopped", "failed"]);

function RunCard({ run, onChanged }: { run: RunRow; onChanged: () => void }) {
  const [goal, setGoal] = useState("");
  const [failed, setFailed] = useState("");
  const [busy, setBusy] = useState(false);
  // The list row has no goal: it does not change, so it is read once.
  useEffect(() => {
    let live = true;
    runsApi.get(run.id).then(
      (r) => live && setGoal(r.goal),
      () => {
        // the title stands for it
      },
    );
    return () => {
      live = false;
    };
  }, [run.id]);
  const stop = () => {
    setBusy(true);
    setFailed("");
    runsApi
      .stop(run.id)
      .then(onChanged, (e: unknown) => setFailed(errorMessage(e)))
      .finally(() => setBusy(false));
  };
  return (
    <div className="wf-card" role="group" aria-label={`Run of ${run.workflow}`} data-run={run.id}>
      <div className="wf-card-head">
        <strong className="wf-card-name">{run.workflow}</strong>
        <span className="wf-card-state">{runWord(run.state)}</span>
        <span className="wf-card-count">{run.done}/{run.total} tasks done</span>
      </div>
      <div className="wf-card-goal">{goal || run.title}</div>
      {failed && <div className="wf-refusal" role="alert">{failed}</div>}
      <div className="wf-card-actions">
        <button type="button" onClick={() => patch({ view: "runs", placeId: run.id, placeSub: null })}>Open run</button>
        {!ENDED.has(run.state) && (
          <button type="button" className="danger" disabled={busy} onClick={stop}>Stop</button>
        )}
      </div>
    </div>
  );
}

export default function RunCards({ session, onGrow }: { session: string | null; onGrow: () => void }) {
  const tick = useStore().runsTick;
  const [read, setRead] = useState<{ session: string; runs: RunRow[] } | null>(null);
  const [again, setAgain] = useState(0);
  useEffect(() => {
    if (!session) return;
    let live = true;
    // A moment after the last event of a burst, as the Runs view does.
    const t = setTimeout(() => {
      runsApi.list().then(
        (r) => live && setRead({ session, runs: r.runs.filter((x) => x.originSession === session).sort((a, b) => a.createdAt.localeCompare(b.createdAt)) }),
        () => {
          // a daemon without runs: no cards
        },
      );
    }, 80);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [session, tick, again]);
  const runs = read && read.session === session ? read.runs : [];
  useEffect(() => {
    onGrow();
  }, [runs.length, onGrow]);
  return runs.map((run) => <RunCard key={run.id} run={run} onChanged={() => setAgain((n) => n + 1)} />);
}
