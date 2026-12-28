// "Add to a set" on a run that ended (workflows.md section 32.2): the run joins an existing set (a new revision) or a new one. The daemon
// says why a run cannot join.
import { useEffect, useState } from "react";
import Select from "../../../settings/Select";
import { errorMessage, type Run } from "../api";
import { backtestApi, type SetRow } from "./api";

export default function AddToSet({ run }: { run: Run }) {
  const [sets, setSets] = useState<SetRow[] | null>(null);
  const [set, setSet] = useState("");
  const [name, setName] = useState("");
  const [note, setNote] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let live = true;
    backtestApi.sets().then(
      (r) => live && setSets(r.sets),
      () => {
        // a daemon without the route: no button
      },
    );
    return () => {
      live = false;
    };
  }, []);
  if (!sets || !(run.state === "done" || run.state === "failed" || run.state === "stopped") || run.backtest) return null;
  const to = set || name.trim();
  const add = () => {
    if (busy || !to) return;
    setBusy(true);
    (set ? backtestApi.revise(set, { add: [run.id] }) : backtestApi.createSet(to, [run.id])).then(
      (r) => (setError(""), setNote(`Added to ${r.name}, revision ${r.revision}. A run in a set is not deleted.`)),
      (e) => (setNote(""), setError(errorMessage(e))),
    ).finally(() => setBusy(false));
  };
  return (
    <div className="bt-add" data-add-to-set>
      <h3>Evaluation set</h3>
      <div className="rn-actions">
        <Select value={set} aria-label="Set to add this run to" onChange={(e) => setSet(e.target.value)}>
          <option value="">a new set</option>
          {sets.map((s) => (
            <option key={s.name} value={s.name}>{s.name}</option>
          ))}
        </Select>
        {!set && <input type="text" aria-label="Name of the new set" placeholder="name of the set" value={name} onChange={(e) => setName(e.target.value)} />}
        <button type="button" disabled={busy || !to} onClick={add}>Add to a set</button>
      </div>
      {note && <p className="rn-none" role="status">{note}</p>}
      {error && <div className="rn-error" role="alert">{error}</div>}
    </div>
  );
}
