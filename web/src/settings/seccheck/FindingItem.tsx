// One finding: how bad, where, how sure, what to do. Accepting it needs a reason and an end date (the daemon's limits, shown as
// the form's). What was kept as evidence opens on a click.
import { useState, type FormEvent } from "react";
import { Badge, Field } from "../ui";
import { ApiError } from "../../api";
import { secApi, why, type Finding } from "./api";
import FindingActions, { type ProjectChoice } from "./FindingActions";
import { capital, day, SEVERITY } from "./words";

const REASON_MAX = 500;
const DAYS_MAX = 180;
/** A day as the daemon reads it (`YYYY-MM-DD`, that day's start in UTC), `ahead` days from now. */
const dayAhead = (ahead: number) => new Date(Date.now() + ahead * 86_400_000).toISOString().slice(0, 10);

export default function FindingItem({ finding, target, projects, onChanged, onRetest }: { finding: Finding; target: string; projects: ProjectChoice[]; onChanged: () => void; onRetest: () => Promise<unknown> }) {
  const [form, setForm] = useState(false);
  const [reason, setReason] = useState("");
  const [until, setUntil] = useState("");
  const [error, setError] = useState("");
  const [evidence, setEvidence] = useState<{ text: string; bad: boolean } | null>(null);
  const severity = SEVERITY[finding.severity] ?? { word: finding.severity, tone: "warn" as const };
  const min = dayAhead(1);
  const max = dayAhead(DAYS_MAX);
  const dateProblem = until && (until < min || until > max) ? `Pick a day from tomorrow to ${DAYS_MAX} days ahead.` : "";

  const change = (body: Parameters<typeof secApi.setState>[1]) => {
    setError("");
    secApi.setState(finding.id, body).then(
      () => {
        setForm(false);
        onChanged();
      },
      (e: unknown) => setError(why(e)),
    );
  };
  const accept = (e: FormEvent) => {
    e.preventDefault();
    change({ state: "accepted", reason: reason.trim(), until });
  };
  // The snapshots of the retests are listed as retests below, not mixed into what was found.
  const found = finding.evidence.filter((r) => r.role !== "verification");
  const show = () => {
    if (evidence) return setEvidence(null);
    Promise.all(found.map((r) => secApi.evidence(finding.id, r.sha256))).then(
      (pieces) => setEvidence({ text: pieces.map((p) => p.text).join("\n"), bad: false }),
      (e: unknown) => {
        const changed = e instanceof ApiError && e.code === "evidence_mismatch";
        setEvidence({ text: changed ? `The kept evidence cannot be trusted: ${why(e)}` : why(e), bad: true });
      },
    );
  };

  return (
    <article className="sc-finding" aria-label={`${finding.title}: ${finding.where}`}>
      <div className="sc-head">
        <Badge tone={severity.tone}>{severity.word}</Badge>
        <Badge tone="neutral">{finding.state === "open" ? "Open" : finding.state === "fixed" ? "Fixed" : "Accepted"}</Badge>
        <h4>{capital(finding.title)}</h4>
      </div>
      <p className="sc-value">
        In {target}: <code>{finding.where}</code>
      </p>
      <p className="hint">How sure: {finding.caveat}</p>
      {finding.claim && <p className="sc-claim">Written by a model, not checked: {finding.claim}</p>}
      <p>What to do: {finding.fix}</p>
      {finding.state === "accepted" && (
        <p className="hint">
          Accepted until {finding.acceptedUntil !== undefined && day(finding.acceptedUntil)}: {finding.acceptedReason}
        </p>
      )}
      <div className="sc-actions">
        {found.length > 0 && (
          <button type="button" aria-expanded={!!evidence} onClick={show}>
            {evidence ? "Hide what was found" : "Show what was found"}
          </button>
        )}
        {finding.state === "open" && !form && (
          <button type="button" onClick={() => setForm(true)}>
            Accept
          </button>
        )}
        {finding.state === "accepted" && (
          <button type="button" onClick={() => change({ state: "open" })}>
            Open again
          </button>
        )}
      </div>
      {evidence &&
        (evidence.bad ? (
          <p className="ui-inline-bad" role="alert">
            {evidence.text}
          </p>
        ) : (
          <pre className="sc-evidence" tabIndex={0} aria-label="What was found">
            {evidence.text}
          </pre>
        ))}
      {form && finding.state === "open" && (
        <form className="ui-form sc-accept" onSubmit={accept}>
          <Field label="Why is this all right?" hint={`At most ${REASON_MAX} characters.`}>
            <textarea name="sc-reason" value={reason} maxLength={REASON_MAX} rows={2} onChange={(e) => setReason(e.target.value)} />
          </Field>
          <Field label="Until" hint={`At most ${DAYS_MAX} days ahead. After that day it is open again.`}>
            <input name="sc-until" type="date" value={until} min={min} max={max} onChange={(e) => setUntil(e.target.value)} />
          </Field>
          {dateProblem && (
            <p className="ui-inline-bad" role="alert">
              {dateProblem}
            </p>
          )}
          <div className="row">
            <button className="primary" type="submit" disabled={!reason.trim() || !until || !!dateProblem}>
              Accept until then
            </button>
            <button type="button" onClick={() => setForm(false)}>
              Cancel
            </button>
          </div>
        </form>
      )}
      {error && (
        <p className="ui-inline-bad" role="alert">
          {error}
        </p>
      )}
      <FindingActions finding={finding} projects={projects} onChanged={onChanged} onRetest={onRetest} />
    </article>
  );
}
