// The session review (factory.md section 9.8): the owner starts it, reads each finding with its evidence and decides it: Accept (one
// self ticket in the backlog, nothing starts), Drop (never proposed again) or Same as a ticket. Text of a session is shown as text only.
import { useCallback, useEffect, useState } from "react";
import { openSession } from "../../store";
import Select from "../../settings/Select";
import { errorMessage, type Ticket } from "./api";
import { KIND_LABEL, OUTCOME_LABEL, reviewApi, type Finding, type ReviewView } from "./reviewApi";

interface Props {
  /** The tickets a finding may be joined to (KAgent's, not done or dropped). */
  joinable: Ticket[];
  onOpenTicket: (key: string) => void;
  /** A ticket was made or noted: the list reads again. */
  onTickets: () => void;
}

function why(v: ReviewView): string {
  if (!v.enabled) return "The session review is off: switch it on in Settings -> Coding agents -> Review and research.";
  if (v.running) return "A review is going on.";
  if (v.today >= v.sessionsPerDay) return "The day's cap is reached: sessions found by code still become findings, Claude Code reads them tomorrow.";
  return "";
}

interface CardProps {
  f: Finding;
  joinable: Ticket[];
  busy: boolean;
  onAccept: () => void;
  onDrop: () => void;
  onJoin: (key: string) => void;
  onOpen: (key: string) => void;
}

function Card({ f, joinable, busy, onAccept, onDrop, onJoin, onOpen }: CardProps) {
  const [key, setKey] = useState("");
  return (
    <article className="rv-f" aria-label={f.title}>
      <div className="rv-f-head">
        <h4>{f.title}</h4>
        <span className="rv-pill">{KIND_LABEL[f.kind] ?? f.kind}</span>
        <span className={`rv-pill rv-sure-${f.sure}`}>sure: {f.sure}</span>
        <span className="rv-by">{f.by === "claude" ? "by Claude Code" : "found by code"}</span>
      </div>
      <p className="rv-from">
        In{" "}
        <button type="button" className="tk-linkbtn" onClick={() => void openSession(f.session)}>
          {f.sessionTitle || f.session}
        </button>
      </p>
      <p className="rv-happened">{f.happened}</p>
      <ul className="rv-ev" aria-label="Evidence">
        {f.evidence.map((e) => (
          <li key={e.message}>
            <span className="rv-num">#{e.message}</span> {e.quote ? <q>{e.quote}</q> : <span className="rv-dim">(no text)</span>}
          </li>
        ))}
      </ul>
      <div className="rv-prop">
        <span className="rv-dim">Proposed ticket</span> <strong>{f.ticket.title}</strong>
        <ul>
          {f.ticket.doneWhen.map((l, i) => (
            <li key={i}>{l}</li>
          ))}
        </ul>
      </div>
      {f.state === "proposed" ? (
        <div className="rv-actions">
          <button type="button" className="primary" disabled={busy} onClick={onAccept}>Accept</button>
          <button type="button" disabled={busy} onClick={onDrop}>Drop</button>
          <span className="rv-join">
            <Select id={`rv-join-${f.id}`} aria-label={`Same as a ticket: ${f.title}`} value={key} onChange={(e) => setKey(e.target.value)}>
              <option value="">Same as...</option>
              {joinable.map((t) => (
                <option key={t.key} value={t.key}>{`${t.key} ${t.title}`}</option>
              ))}
            </Select>
            <button type="button" disabled={busy || !key} onClick={() => onJoin(key)}>Join</button>
          </span>
        </div>
      ) : (
        <p className="rv-decided">
          {f.state === "dropped" ? (
            "Dropped: it is not proposed again."
          ) : (
            <>
              {f.state === "accepted" ? "Accepted as " : "Same as "}
              <button type="button" className="tk-linkbtn" onClick={() => onOpen(f.ticketKey ?? "")}>{f.ticketKey}</button>
            </>
          )}
        </p>
      )}
    </article>
  );
}

export default function Review({ joinable, onOpenTicket, onTickets }: Props) {
  const [v, setV] = useState<ReviewView | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  const load = useCallback(() => {
    reviewApi.get().then(
      (view) => {
        setV(view);
      },
      (e) => {
        setError(errorMessage(e));
      },
    );
  }, []);
  useEffect(() => {
    load();
  }, [load]);
  // While a review goes on the page asks every 2 seconds (factory.md section 9.6).
  useEffect(() => {
    if (!v?.running) return;
    const t = window.setTimeout(load, 2000);
    return () => {
      window.clearTimeout(t);
    };
  }, [v, load]);
  const act = async (fn: () => Promise<unknown>, done: string) => {
    setBusy(true);
    try {
      await fn();
      setError("");
      setNote(done);
      onTickets();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
      load();
    }
  };
  if (!v) return <div className="rv">{error ? <div className="tk-error" role="alert">{error}</div> : <p className="rv-dim">Reading the session review...</p>}</div>;
  const blocked = why(v);
  const proposed = v.findings.filter((f) => f.state === "proposed");
  const decided = v.findings.filter((f) => f.state !== "proposed");
  return (
    <div className="rv">
      <div className="rv-head">
        <button type="button" className="primary" disabled={busy || !!blocked} onClick={() => void act(() => reviewApi.start(), "The review started.")}>
          Review today's sessions
        </button>
        <span className="rv-count">{`${v.today} of ${v.sessionsPerDay} sessions reviewed by Claude Code today`}</span>
      </div>
      {blocked && <p className="rv-why">{blocked}</p>}
      <p className="rv-dim">Plain code reads each finished session first; only one where something went wrong is read by Claude Code. Nothing here starts work: an accepted finding is a ticket in the backlog.</p>
      {error && <div className="tk-error" role="alert">{error}</div>}
      <div className="tk-live" role="status" aria-live="polite">{note}</div>
      {v.last && v.last.sessions.length > 0 && (
        <section className="rv-last" aria-label="The last review">
          <h3>{v.last.endedAt ? "The last review" : "Reviewing now"}</h3>
          <ul>
            {v.last.sessions.map((s) => (
              <li key={s.id}>
                <span className="rv-s-title">{s.title || s.id}</span>
                <span className={`rv-pill rv-o-${s.outcome}`}>{OUTCOME_LABEL[s.outcome]}</span>
                <span className="rv-dim">{`${s.findings} new${s.dropped ? `, ${s.dropped} dropped` : ""}`}</span>
                {s.reason && <span className="rv-reason">{s.reason}</span>}
              </li>
            ))}
          </ul>
        </section>
      )}
      <h3>{`Proposed (${proposed.length})`}</h3>
      {proposed.length === 0 && <p className="rv-dim">No finding waits for you.</p>}
      {proposed.map((f) => (
        <Card
          key={f.id}
          f={f}
          joinable={joinable}
          busy={busy}
          onOpen={onOpenTicket}
          onAccept={() => void act(() => reviewApi.accept(f.id), "Accepted: a ticket in the backlog.")}
          onDrop={() => void act(() => reviewApi.drop(f.id), "Dropped.")}
          onJoin={(key) => void act(() => reviewApi.join(f.id, key), `Joined to ${key}.`)}
        />
      ))}
      {decided.length > 0 && (
        <details className="rv-done">
          <summary>{`Decided (${decided.length})`}</summary>
          {decided.map((f) => (
            <Card key={f.id} f={f} joinable={joinable} busy onAccept={() => undefined} onDrop={() => undefined} onJoin={() => undefined} onOpen={onOpenTicket} />
          ))}
        </details>
      )}
    </div>
  );
}
