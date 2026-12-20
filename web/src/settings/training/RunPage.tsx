// One run (training.md section 15): live counts, the loss curve, the before and after table, the files, and the buttons.
import { useCallback, useEffect, useState } from "react";
import { api } from "../../api";
import { Badge, Confirm, GroupCard, type BadgeTone } from "../ui";
import LossCurve from "./LossCurve";
import { RunSourcesCard } from "./Sources";
import { stateWord, trainingApi, type RunView } from "./api";
import Select from "../Select";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));
const tone = (s: RunView["state"]): BadgeTone => (s === "done" ? "ok" : s === "failed" ? "bad" : s === "paused" || s === "cancelled" ? "warn" : "accent");
const size = (b: number) => (b > 1e9 ? `${(b / 1e9).toFixed(1)} GB` : b > 1e6 ? `${(b / 1e6).toFixed(1)} MB` : b > 1e3 ? `${(b / 1e3).toFixed(1)} KB` : `${b} B`);

function Counts({ r }: { r: RunView }) {
  const c = r.counts;
  const dropped = Object.values(c.dropped).reduce((a, b) => a + b, 0);
  return (
    <>
      <dl className="tr-counts" data-testid="counts">
        <div><dt>Generated</dt><dd>{c.generated} of {r.config.budget.samples}</dd></div>
        {c.fromCode > 0 && <div><dt>With your code</dt><dd>{c.fromCode}</dd></div>}
        {c.imported > 0 && <div><dt>From datasets</dt><dd>{c.imported}</dd></div>}
        <div><dt>Accepted</dt><dd>{c.accepted}</dd></div>
        <div><dt>Rejected</dt><dd>{c.rejected}</dd></div>
        <div><dt>Skipped</dt><dd>{c.skipped}</dd></div>
        <div><dt>Dropped answers</dt><dd>{dropped}</dd></div>
        <div><dt>Requests</dt><dd>{c.requests}{r.config.budget.maxRequests ? ` of ${r.config.budget.maxRequests}` : ""}</dd></div>
        <div><dt>Spent</dt><dd>${r.spend.usd.toFixed(2)}{r.config.budget.maxUsd != null ? ` of $${r.config.budget.maxUsd}` : ""}{r.spend.unpriced > 0 ? ` (${r.spend.unpriced} answers without a cost)` : ""}</dd></div>
      </dl>
      {(r.topRejections.length > 0 || r.topDropped.length > 0) && (
        <div className="tr-reasons" data-testid="reasons">
          {r.topRejections.length > 0 && (
            <div>
              <h4>Why samples were rejected or skipped</h4>
              <ul>{r.topRejections.map((x) => <li key={x.reason}><b>{x.count}</b> {x.reason}</li>)}</ul>
            </div>
          )}
          {r.topDropped.length > 0 && (
            <div>
              <h4>Why answers were dropped</h4>
              <ul>{r.topDropped.map((x) => <li key={x.reason}><b>{x.count}</b> {x.reason}</li>)}</ul>
            </div>
          )}
        </div>
      )}
    </>
  );
}

function Before({ r }: { r: RunView }) {
  const e = r.eval;
  if (!e) return null;
  return (
    <GroupCard title="Before and after" description={`The base (${e.baseModel}) and the trained model answered the same held-out tasks; the same validator checked every answer.`}>
      <table className="tr-table" data-testid="before-after">
        <thead>
          <tr><th>Held-out concept</th><th>Tasks</th><th>Base</th><th>Trained</th></tr>
        </thead>
        <tbody>
          {e.heldout.perConcept.map((c) => (
            <tr key={c.concept}><td>{c.concept}</td><td>{c.n}</td><td>{c.base}</td><td>{c.trained}</td></tr>
          ))}
          <tr className="tr-total"><td>All held-out</td><td>{e.heldout.n}</td><td>{e.heldout.baseRate.toFixed(1)} %</td><td>{e.heldout.trainedRate.toFixed(1)} % ({e.heldout.changePoints >= 0 ? "+" : ""}{e.heldout.changePoints.toFixed(1)} points)</td></tr>
          <tr className="tr-total"><td>General tasks</td><td>{e.general.n}</td><td>{e.general.baseRate.toFixed(1)} %</td><td>{e.general.trainedRate.toFixed(1)} % ({e.general.changePoints >= 0 ? "+" : ""}{e.general.changePoints.toFixed(1)} points)</td></tr>
        </tbody>
      </table>
      <p className={e.offer.offered ? "tr-offer ok" : "tr-offer"} data-testid="offer">
        <b>{e.offer.offered ? "Offered." : "Not offered."}</b> {e.offer.reasons.join(" ")} The rule: at least {e.rule.minTasks} held-out tasks, {e.rule.marginPoints} points better than the base, general tasks not more than {e.rule.generalTolerancePoints} points worse.
      </p>
    </GroupCard>
  );
}

function Use({ r }: { r: RunView }) {
  const [profiles, setProfiles] = useState<string[]>([]);
  const [job, setJob] = useState("fast");
  const [note, setNote] = useState<{ text: string; bad: boolean } | null>(null);
  useEffect(() => {
    void api
      .get<{ agents: { name: string; builtIn?: boolean }[] }>("/api/agents")
      .then((a) => {
        setProfiles(a.agents.filter((p) => !p.builtIn).map((p) => p.name));
      })
      .catch(() => undefined);
  }, []);
  return (
    <GroupCard title="Use this model for..." description="Nothing is switched by itself: you choose the job.">
      <div className="row">
        <Select aria-label="Job" value={job} onChange={(e) => setJob(e.target.value)}>
          <option value="fast">The fast model</option>
          {profiles.map((p) => (
            <option key={p} value={`subagent:${p}`}>The subagent profile {p}</option>
          ))}
        </Select>
        <button
          className="primary"
          onClick={() => {
            setNote(null);
            trainingApi
              .use(r.id, job)
              .then((x) => {
                setNote({ text: `Done: ${x.model} is now used for ${job === "fast" ? "the fast model" : job}.`, bad: false });
              })
              .catch((e: unknown) => {
                setNote({ text: reason(e), bad: true });
              });
          }}
        >
          Use this model
        </button>
      </div>
      <p className="hint">A coder profile has no model setting in this version, so it is not offered here.</p>
      {note && <p className={note.bad ? "ui-inline-bad" : "ui-ok-text"} role="status">{note.text}</p>}
    </GroupCard>
  );
}

export default function RunPage({ id, onBack, onChanged }: { id: string; onBack: () => void; onChanged: () => void }) {
  const [run, setRun] = useState<RunView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [ask, setAsk] = useState<"cancel" | "remove" | null>(null);
  const load = useCallback(() => {
    trainingApi
      .run(id)
      .then((r) => {
        setRun(r.run);
        setError(null);
      })
      .catch((e: unknown) => {
        setError(reason(e));
      });
  }, [id]);
  useEffect(() => {
    load();
    const t = setInterval(load, 2000);
    return () => {
      clearInterval(t);
    };
  }, [load]);
  const act = (f: () => Promise<unknown>) => {
    setError(null);
    f()
      .then(() => {
        load();
        onChanged();
      })
      .catch((e: unknown) => {
        setError(reason(e));
      });
  };
  if (!run) return <p className="hint">{error ?? "Reading the run..."}</p>;
  const live = run.state === "preparing" || run.state === "generating" || run.state === "validating" || run.state === "training" || run.state === "evaluating";
  const auto = run.state === "paused" && (run.pause?.kind === "window" || run.pause?.kind === "card");
  const canResume = (run.state === "paused" && !auto) || (run.state === "failed" && run.stage !== null);
  const over = run.state === "done" || run.state === "cancelled" || run.state === "failed";
  return (
    <div className="tr-run" data-testid="run-page" data-state={run.state}>
      <div className="row tr-run-head">
        <button onClick={onBack}>All runs</button>
        <h3>{run.label}</h3>
        <Badge tone={tone(run.state)}>{stateWord(run)}</Badge>
        {run.tryPipeline && <Badge tone="neutral">try of the pipeline</Badge>}
        <span className="tr-grow" />
        {(live || auto) && <button onClick={() => act(() => trainingApi.pause(run.id))}>Pause</button>}
        {canResume && <button className="primary" onClick={() => act(() => trainingApi.resume(run.id))}>Resume</button>}
        {!run.state.startsWith("done") && run.state !== "cancelled" && <button onClick={() => setAsk("cancel")}>Cancel</button>}
        {over && !run.going && <button onClick={() => setAsk("remove")}>Remove</button>}
      </div>
      {run.pause && <p className="tr-pause" data-testid="pause">{run.pause.message}</p>}
      {run.error && <p className="ui-inline-bad" data-testid="run-error">{run.error}</p>}
      {error && <p className="ui-inline-bad">{error}</p>}

      <GroupCard title="Samples">
        <Counts r={run} />
      </GroupCard>
      {run.sources && (run.sources.code.length > 0 || run.sources.datasets.length > 0) && <RunSourcesCard s={run.sources} />}
      <GroupCard title="Training" description={run.train.total > 0 ? `Step ${run.train.step} of ${run.train.total}${run.train.loss != null ? `, loss ${run.train.loss.toFixed(3)}` : ""}` : "Not started."}>
        {run.train.total > 0 && <progress aria-label="Training progress" max={run.train.total} value={run.train.step} />}
        <LossCurve points={run.loss} total={run.train.total} />
      </GroupCard>
      {run.state === "evaluating" && <p className="hint" data-testid="eval-progress">Checking answers: {run.counts.evaluated} of {run.counts.toEvaluate}.</p>}
      <Before r={run} />
      {run.model?.offered && <Use r={run} />}
      {run.model && (
        <GroupCard title="The model">
          <p className="hint" data-testid="model-files">{run.model.gguf}</p>
          <p className="hint">{run.model.offered ? "Registered with the local runtime, tagged \"trained here\" in Local models." : "Kept as a file in your models folder, tagged \"trained here\" in Local models; not registered."}</p>
        </GroupCard>
      )}
      <GroupCard title="Files">
        <ul className="tr-files" data-testid="files">
          {run.files.map((f) => (
            <li key={f.name}><code>{f.name}</code> <span className="hint">{f.dir ? "folder" : size(f.bytes)}</span></li>
          ))}
        </ul>
        {run.log.length > 0 && <pre className="tr-tail" aria-label="Log">{run.log.slice(-12).join("\n")}</pre>}
      </GroupCard>
      {ask === "cancel" && <Confirm title="Cancel this run?" body="What is going stops and the run ends. The files stay." confirmLabel="Cancel the run" danger onConfirm={() => { setAsk(null); act(() => trainingApi.cancel(run.id)); }} onCancel={() => setAsk(null)} />}
      {ask === "remove" && <Confirm title="Remove this run?" body="Its folder is deleted: the samples, the logs and the checkpoints. A model kept in your models folder stays." confirmLabel="Remove" danger onConfirm={() => { setAsk(null); trainingApi.remove(run.id).then(() => { onChanged(); onBack(); }).catch((e: unknown) => setError(reason(e))); }} onCancel={() => setAsk(null)} />}
    </div>
  );
}
