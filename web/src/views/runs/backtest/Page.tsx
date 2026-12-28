// Runs -> Backtest (workflows.md section 32): the evaluation sets with their revisions, the start form, and the backtests.
import { useCallback, useEffect, useState } from "react";
import { Confirm } from "../../../settings/ui";
import { useStore } from "../../../store";
import { errorMessage } from "../api";
import { backtestApi, STATE_WORD, type Backtest, type SetDetail, type SetRow } from "./api";
import Start from "./Start";
import View from "./View";
import "./backtest.css";

export default function BacktestPage({ titles, onRun }: { titles: Record<string, string>; onRun: (run: string) => void }) {
  const s = useStore();
  const [sets, setSets] = useState<SetRow[]>([]);
  const [backtests, setBacktests] = useState<Backtest[]>([]);
  const [name, setName] = useState("");
  const [set, setSet] = useState<SetDetail | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [deleting, setDeleting] = useState(false);
  const read = useCallback(() => {
    Promise.all([backtestApi.sets(), backtestApi.list()]).then(
      ([a, b]) => (setSets(a.sets), setBacktests([...b.backtests].sort((x, y) => y.createdAt.localeCompare(x.createdAt))), setError("")),
      (e) => setError(errorMessage(e)),
    );
  }, []);
  useEffect(() => {
    const t = setTimeout(read, 60);
    return () => {
      clearTimeout(t);
    };
  }, [s.runsTick, read]);
  const show = useCallback((want: string) => {
    backtestApi.set(want).then(
      (d) => (setSet(d), setError("")),
      (e) => setError(errorMessage(e)),
    );
  }, []);
  useEffect(() => {
    setSet(null);
    if (name) show(name);
  }, [name, show]);
  const remove = (run: string) => {
    backtestApi.revise(name, { remove: [run] }).then(
      () => (show(name), read()),
      (e) => setError(errorMessage(e)),
    );
  };
  const deleteSet = () => {
    setDeleting(false);
    backtestApi.deleteSet(name).then(
      () => (setName(""), setOpen(null), read()),
      (e) => setError(errorMessage(e)),
    );
  };
  const latest = set?.revisions[set.revisions.length - 1];
  return (
    <div className="cmp bt-page">
      <h2>Backtest</h2>
      <p className="rn-none">Collect runs that ended in an evaluation set (the button is on the run's page), then replay them with another model or profile and see the recorded facts of both.</p>
      {error && <div className="rn-error" role="alert">{error}</div>}
      <h3>Evaluation sets</h3>
      {sets.length === 0 && <p className="rn-none">No set yet. Open a run that ended and choose Add to a set.</p>}
      <div className="rn-actions" role="group" aria-label="Evaluation sets">
        {sets.map((x) => (
          <button key={x.name} type="button" data-set={x.name} aria-pressed={name === x.name} onClick={() => { setOpen(null); setName(name === x.name ? "" : x.name); }}>
            {x.name} (revision {x.revision}, {x.runs} run{x.runs === 1 ? "" : "s"})
          </button>
        ))}
      </div>
      {set && latest && (
        <>
          <ul className="bt-items" aria-label={`Runs of ${set.name}`}>
            {latest.runs.map((r) => (
              <li key={r.run} data-set-run={r.run}>
                <button type="button" className="bt-link" onClick={() => onRun(r.run)}>{titles[r.run] ?? r.run}</button>
                <span className="rn-none"> {r.workflow}, from <code>{r.base.slice(0, 8)}</code> </span>
                <button type="button" aria-label={`Remove ${titles[r.run] ?? r.run} from the set`} disabled={latest.runs.length < 2} onClick={() => remove(r.run)}>Remove (new revision)</button>
              </li>
            ))}
          </ul>
          <details className="bt-revisions">
            <summary>Revisions</summary>
            <ul>
              {set.revisions.map((r) => (
                <li key={r.revision}>Revision {r.revision}, {new Date(r.createdAt).toLocaleString()}: {r.runs.map((k) => titles[k.run] ?? k.run).join(", ")}{r.note ? ` (${r.note})` : ""}</li>
              ))}
            </ul>
          </details>
          <div className="rn-actions">
            <button type="button" className="danger" onClick={() => setDeleting(true)}>Delete set</button>
          </div>
          {deleting && (
            <Confirm
              title={`Delete the set ${set.name}?`}
              body="Every revision of the set goes. Its runs stay and are no longer kept for it. Finished backtests of it keep their facts and say that the set was deleted. This cannot be undone."
              confirmLabel="Delete"
              danger
              onCancel={() => setDeleting(false)}
              onConfirm={deleteSet}
            />
          )}
          <Start key={set.name} set={set} onStarted={(d) => { setOpen(d.backtest.id); read(); }} />
        </>
      )}
      {backtests.length > 0 && (
        <>
          <h3>Backtests</h3>
          <div className="rn-actions" role="group" aria-label="Backtests">
            {backtests.map((b) => (
              <button key={b.id} type="button" data-bt={b.id} aria-pressed={open === b.id} onClick={() => setOpen(open === b.id ? null : b.id)}>
                {b.set} r{b.revision}: {STATE_WORD[b.state]}
              </button>
            ))}
          </div>
        </>
      )}
      {open && <View key={open} id={open} onRun={onRun} />}
    </div>
  );
}
