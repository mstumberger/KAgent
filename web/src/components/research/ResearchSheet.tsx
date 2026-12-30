// The sheet of `/research` (research.md section 1): the question as it will be used, the depth, the sites, the most it may cost, and what
// leaves the machine. Nothing starts before Start.
import { useEffect, useRef, useState, type FormEvent } from "react";
import { useOverlay } from "../../router/overlays";
import { closeSheet, failed, hosts, loadResearch, startResearch, useResearch, type Depth } from "./research";
import "./research.css";

const NAMES: Record<Depth, string> = { quick: "Quick", normal: "Normal", thorough: "Thorough" };

export default function ResearchSheet({ session }: { session: string | null }) {
  const { sheet } = useResearch();
  if (!sheet || sheet.session !== session) return null;
  return <Form key={sheet.session} session={sheet.session} first={sheet.question} />;
}

function Form({ session, first }: { session: string; first: string }) {
  useOverlay(true, closeSheet);
  const offer = useResearch().offers[session];
  const [question, setQuestion] = useState(first);
  const [picked, setPicked] = useState<Depth | null>(null);
  const [cost, setCost] = useState<string | null>(null);
  const [sites, setSites] = useState("");
  const [without, setWithout] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const box = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    // The models and their prices as they are now, not as they were when the conversation was opened.
    loadResearch(session).catch(failed);
    box.current?.focus();
  }, [session]);
  const depth = picked ?? offer?.depth ?? "normal";
  const plan = offer?.depths.find((d) => d.depth === depth);
  const amount = cost ?? plan?.maxCost ?? "";
  const start = (e: FormEvent) => {
    e.preventDefault();
    if (busy || !offer || offer.refusal || !question.trim()) return;
    setBusy(true);
    setError("");
    startResearch(session, { question: question.trim(), depth, sites: hosts(sites), without: hosts(without), ...(offer.priced && amount.trim() ? { maxCost: amount.trim() } : {}) })
      .then(closeSheet, (err: unknown) => {
        setError(err instanceof Error ? err.message : String(err));
        setBusy(false);
      });
  };
  return (
    <form
      className="research-sheet"
      role="dialog"
      aria-label="Deep research"
      onSubmit={start}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        e.stopPropagation();
        closeSheet();
      }}
    >
      <div className="research-title">Deep research</div>
      <label className="research-field">
        <span>Question</span>
        <textarea ref={box} rows={2} maxLength={1000} value={question} onChange={(e) => setQuestion(e.target.value)} placeholder="A question one page does not answer" />
      </label>
      <div className="research-depths" role="radiogroup" aria-label="Depth">
        {(offer?.depths ?? []).map((d) => (
          <button type="button" key={d.depth} role="radio" aria-checked={d.depth === depth} data-depth={d.depth} className={d.depth === depth ? "on" : ""} onClick={() => setPicked(d.depth)}>
            <b>{NAMES[d.depth]}</b>
            <span>
              {d.pages} pages, {d.minutes} min
            </span>
          </button>
        ))}
      </div>
      <div className="research-row">
        <label className="research-field">
          <span>Only these sites</span>
          <input value={sites} onChange={(e) => setSites(e.target.value)} placeholder="any" />
        </label>
        <label className="research-field">
          <span>Never these sites</span>
          <input value={without} onChange={(e) => setWithout(e.target.value)} placeholder="none" />
        </label>
        {offer?.priced && (
          <label className="research-field research-cost">
            <span>At most ({offer.currency})</span>
            <input inputMode="decimal" value={amount} onChange={(e) => setCost(e.target.value)} />
          </label>
        )}
      </div>
      {offer && !offer.refusal && (
        <p className="research-note">
          The question goes to your search engines as queries. Model: {offer.model}
          {offer.reader !== offer.model && <>; pages are read by {offer.reader}</>}.{!offer.priced && " Its price is not known, so only the pages and the time limit it."}
        </p>
      )}
      {(error || offer?.refusal) && (
        <p className="research-error" role="alert">
          {error || offer?.refusal}
        </p>
      )}
      <div className="research-buttons">
        <button type="button" onClick={closeSheet}>
          Cancel
        </button>
        <button type="submit" className="primary" disabled={busy || !offer || !!offer.refusal || !question.trim()}>
          Start
        </button>
      </div>
    </form>
  );
}
