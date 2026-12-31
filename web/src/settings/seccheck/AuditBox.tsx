// The deep audit of one repository (security-checks.md section 21): which model would read the code, the switch for a cloud model, Start,
// Stop, how far it is and how the last one ended. It shows counts and the daemon's own sentences, no path and no text of the repository.
import { useState } from "react";
import { Badge, Confirm, Row, Toggle } from "../ui";
import type { Audit, Target } from "./api";
import { moment, OUTCOME } from "./words";

interface Props {
  target: Target;
  audit: Audit;
  /** The feature is on. */
  enabled: boolean;
  busy: boolean;
  /** Any run of this target is going on. */
  running: boolean;
  onStart: () => void;
  onStop: (run: string) => void;
  onCloud: (on: boolean) => void;
}

export default function AuditBox({ target, audit, enabled, busy, running, onStart, onStop, onCloud }: Props) {
  const [asking, setAsking] = useState(false);
  const { going, model } = audit;
  const last = audit.last?.state === "running" ? undefined : audit.last;
  const then = audit.modelIfCloud;
  // What switching it on would change now. The model settings decide it, today and later.
  const would = !then
    ? "No model you have chosen could read it now."
    : then.local
      ? `The model you have chosen now is ${then.name}, on this computer or your network, so nothing would be sent until you choose a cloud model.`
      : `Now that would be ${then.name}.`;
  const blocked = !enabled ? "Switch on security checks above to start one." : target.proof.state !== "proven" ? "Prove it is yours to start one." : (audit.problem ?? "");
  return (
    <section className="sc-audit" aria-label={`Deep audit of ${target.label}`}>
      <h5>Deep audit</h5>
      <p className="hint">
        A model reads the code and says where it looks weak, then a second reading tries to prove each point wrong. It only reads: nothing is run or changed. Lines that look like a secret are left out before the
        model sees them. It uses at most {audit.requestsMax} model requests and {audit.minutesMax} minutes.
      </p>
      <Row label="This repository's code may be sent to a cloud model" hint="Off: only a model on this computer or your own network reads it. This counts for this repository only.">
        <Toggle title="This repository's code may be sent to a cloud model" checked={audit.cloudCode} disabled={busy} onChange={(on) => (on ? setAsking(true) : onCloud(false))} />
      </Row>
      {model && !going && (
        <p className="hint">
          Model: {model.name}, {model.local ? "on this computer or your network" : "in the cloud"}.
        </p>
      )}
      <div role="status">
        {going && (
          <p>
            Reading, area {going.area} of {going.areas}. Model requests used: {going.requests} of {audit.requestsMax}.
          </p>
        )}
        {blocked && !going && <p className="hint">{blocked}</p>}
      </div>
      <div className="sc-actions">
        {going ? (
          <button type="button" onClick={() => onStop(going.run)}>
            Stop the audit
          </button>
        ) : (
          <button type="button" disabled={busy || running || !!blocked} title={blocked || undefined} onClick={onStart}>
            Start a deep audit
          </button>
        )}
      </div>
      {last?.checks.map((c) => {
        const outcome = OUTCOME[c.outcome] ?? { word: c.outcome, tone: "warn" as const };
        // A run that ended early is not one that looked at everything.
        const partial = c.outcome === "ran" && !!c.note?.startsWith("partial: ");
        return (
          <p key={c.check} className="hint">
            Last audit, {moment(last.at)}: <Badge tone={partial ? "warn" : outcome.tone}>{partial ? "Ended early" : last.state === "refused" ? "Refused" : outcome.word}</Badge> {c.why && `Why: ${c.why}. `}
            {c.note}
          </p>
        );
      })}
      {asking && (
        <Confirm
          danger
          title="Let a cloud model read this code?"
          body={`The code of this repository would then be sent to the provider of the model in your model settings, and kept there under its rules. ${would} When you change your model settings, the next audit uses the new model. Lines that look like a secret are left out, but a secret that does not look like one is sent.`}
          confirmLabel="Allow for this repository"
          onCancel={() => setAsking(false)}
          onConfirm={() => {
            setAsking(false);
            onCloud(true);
          }}
        />
      )}
    </section>
  );
}
