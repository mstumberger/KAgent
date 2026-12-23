// "Went off" (tickets.md section 15): the tickets that need a look, said from facts, and the proposals the owner accepts or refuses.
import { useEffect, useState } from "react";
import { errorMessage, ticketsApi, type Signals as Data } from "./api";

interface Props {
  /** Changes whenever a ticket changed: the facts are read again. */
  tick: number;
  onOpenTicket: (key: string) => void;
  /** After an accept: the list is read again. */
  onChanged: () => void;
}

export default function Signals({ tick, onOpenTicket, onChanged }: Props) {
  const [data, setData] = useState<Data | null>(null);
  const [error, setError] = useState("");
  const [asideName, setAsideName] = useState("");
  useEffect(() => {
    let live = true;
    ticketsApi.signals().then(
      (d) => {
        if (live) setData(d);
      },
      () => {
        // a daemon without the route shows nothing
      },
    );
    return () => {
      live = false;
    };
  }, [tick]);
  const workers = data?.workerSignals ?? [];
  if (!data || (data.signals.length === 0 && data.proposals.length === 0 && workers.length === 0 && !data.recordBroken && !asideName)) return null;
  const answer = (id: string, action: "accept" | "refuse") => {
    ticketsApi.answerProposal(id, action).then(
      () => {
        setError("");
        setData((d) => (d ? { ...d, proposals: d.proposals.filter((p) => p.id !== id) } : d));
        onChanged();
      },
      (e) => setError(errorMessage(e)),
    );
  };
  const setAside = () => {
    ticketsApi.setAsideRecord().then(
      (r) => {
        setError("");
        setAsideName(r.setAside ?? "a new name");
        setData((d) => (d ? { ...d, recordBroken: false } : d));
      },
      (e) => setError(errorMessage(e)),
    );
  };
  const open = (key: string) => (
    <button type="button" className="tk-linkbtn" onClick={() => onOpenTicket(key)}>{key}</button>
  );
  return (
    <section className="tk-went" aria-label="Went off">
      <span className="tk-went-head">Went off</span>
      {error && <div className="tk-error" role="alert">{error}</div>}
      {data.recordBroken && (
        <div className="tk-error" role="alert" data-broken="record">
          The record of what was said once cannot be read, so nothing new is announced and `do` starts nothing. Set it aside to start a
          new one: ticket-signals.json is kept beside it in KAgent's data folder under a new name, nothing is deleted.{" "}
          <button type="button" onClick={setAside}>Set it aside</button>
        </div>
      )}
      {asideName && <div className="tk-none" data-aside="record">The damaged record was set aside as {asideName}.</div>}
      <ul>
        {data.signals.map((s) => (
          <li key={s.id} data-signal={s.kind}>
            <span>
              {open(s.key)}: {s.what}
              {s.new && <span className="tk-went-new">new</span>}
            </span>
          </li>
        ))}
        {workers.map((w) => (
          <li key={`${w.worker}:${w.kind}`} data-worker-signal={w.kind}>
            <span>
              {open(w.key)}: <span className="tk-went-worker">{w.external ? "coder" : "worker"}</span> {w.what}
              {w.external && <span className="tk-none" data-not-known="coder"> (looping, off scope and ignored notes are not known for this kind of worker)</span>}
            </span>
          </li>
        ))}
        {data.proposals.map((p) => (
          <li key={p.id} data-proposal={p.kind}>
            <span>{p.what}</span>
            <span className="tk-ool-actions">
              <button type="button" aria-label={`Accept: ${p.what}`} onClick={() => answer(p.id, "accept")}>Accept</button>
              <button type="button" aria-label={`Refuse: ${p.what}`} onClick={() => answer(p.id, "refuse")}>Refuse</button>
            </span>
          </li>
        ))}
      </ul>
      {data.truncated && <div className="tk-none">More than {data.signals.length} signals: the newest are shown.</div>}
    </section>
  );
}
