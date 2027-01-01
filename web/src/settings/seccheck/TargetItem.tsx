// One target of the list: what it is, whether it is proven yours, its checks and the last run. A check that was skipped or failed
// is said so, with why.
import { Badge } from "../ui";
import type { Check, Target, WatchedServer } from "./api";
import AuditBox from "./AuditBox";
import CopyLine from "./CopyLine";
import DecoyBox from "./DecoyBox";
import Downloads from "./Downloads";
import SignsBox from "./SignsBox";
import { checkTitle, day, KIND, moment, OUTCOME, PROOF } from "./words";

interface Props {
  target: Target;
  checks: Check[];
  watched: WatchedServer[];
  saving: boolean;
  onSigns: (patch: object) => Promise<unknown>;
  enabled: boolean;
  busy: boolean;
  error?: string;
  onVerify: () => void;
  onRun: (check: string) => void;
  onStop: (run: string) => void;
  onRemove: () => void;
  onDecoys: (make: boolean) => void;
  onAudit: () => void;
  onCloud: (on: boolean) => void;
}

/** The check that proves a site has its own button, "Verify". */
const PROOF_CHECK = "proof";

export default function TargetItem({ target, checks, watched, saving, onSigns, enabled, busy, error, onVerify, onRun, onStop, onRemove, onDecoys, onAudit, onCloud }: Props) {
  const { proof, lastRun, kind } = target;
  const proven = proof.state === "proven";
  const open = lastRun?.state === "running" ? lastRun : undefined;
  const mine = checks.filter((c) => c.id !== PROOF_CHECK && c.kinds.includes(kind));
  const blocked = !enabled ? "Switch on security checks above to run a check." : !proven ? "Prove it is yours to run a check." : "";
  const problem = error ?? proof.problem;
  return (
    <article className="sc-target" aria-label={target.label}>
      <div className="sc-head">
        <h4>{target.label}</h4>
        <Badge tone="neutral">{KIND[kind]}</Badge>
        <Badge tone={PROOF[proof.state].tone}>{PROOF[proof.state].word}</Badge>
      </div>
      <p className="hint sc-value">{target.value}</p>
      {proof.at !== undefined && (
        <p className="hint">
          Last proven {day(proof.at)}: {proof.how === "file" ? `the file on the ${kind} holds your line.` : "you added this folder yourself."}
        </p>
      )}
      {kind === "server" && !proven && target.token && (
        <div className="sc-proof">
          <p>
            <b>Prove this server is yours.</b> On the server, as the user your SSH settings name, make this file holding only this line. Then press Verify.
          </p>
          <CopyLine label="File on the server" text="~/.kagent-check" />
          <CopyLine label="Line in the file" text={`kagent-check=${target.token}`} />
        </div>
      )}
      {kind === "server" && <p className="hint">Verify and each check connect with your own SSH settings and keys. They only read and never use sudo.</p>}
      {kind === "site" && !proven && target.token && (
        <div className="sc-proof">
          <p>
            <b>Prove this site is yours.</b> Make a file on the site at this address, holding only this line. Then press Verify.
          </p>
          <CopyLine label="File address" text={`https://${target.value}/.well-known/kagent-check.txt`} />
          <CopyLine label="Line in the file" text={`kagent-check=${target.token}`} />
        </div>
      )}
      {kind === "site" && <p className="hint">The checks ask only what any visitor could ask. No password is tried and nothing is changed.</p>}
      {problem && (
        <p className="ui-inline-bad" role="alert">
          {problem}
        </p>
      )}
      <div className="sc-actions">
        {(kind !== "repo" || !proven) && (
          <button type="button" className={proven ? "" : "primary"} disabled={busy || !!open} onClick={onVerify}>
            {kind !== "repo" && proven ? "Verify again" : "Verify"}
          </button>
        )}
        {open && !target.audit?.going ? (
          <button type="button" onClick={() => onStop(open.id)}>
            Stop
          </button>
        ) : (
          mine.map((c) => (
            <button key={c.id} type="button" disabled={busy || !!open || !!blocked} title={blocked || undefined} onClick={() => onRun(c.id)}>
              Run: {c.title}
            </button>
          ))
        )}
        <button type="button" className="danger" disabled={busy || !!open} onClick={onRemove}>
          Remove
        </button>
      </div>
      {mine.length > 0 && blocked && <p className="hint">{blocked}</p>}
      {lastRun && (
        <div className="sc-run" role="status">
          <p className="hint">
            Last run, {moment(lastRun.at)}
            {(lastRun.state === "stopped" || lastRun.state === "refused") && `, ${lastRun.state}`}
          </p>
          <ul>
            {lastRun.checks.map((c) => {
              const outcome = OUTCOME[c.outcome] ?? { word: c.outcome, tone: "warn" as const };
              return (
                <li key={c.check}>
                  <span>{checkTitle(checks, c.check)}</span> <Badge tone={outcome.tone}>{outcome.word}</Badge>
                  {c.why && <span className="hint">Why: {c.why}</span>}
                  {c.note && <span className="hint">{c.note}</span>}
                </li>
              );
            })}
          </ul>
        </div>
      )}
      {kind === "repo" && target.audit && (
        <AuditBox target={target} audit={target.audit} enabled={enabled} busy={busy} running={!!open} onStart={onAudit} onStop={onStop} onCloud={onCloud} />
      )}
      <Downloads of="targets" id={target.id} label="Download the report" />
      {kind === "server" && (proven || target.signs?.on) && <SignsBox target={target} watched={watched} enabled={enabled} saving={saving} onSigns={onSigns} />}
      {kind === "server" && target.signs?.on && <DecoyBox target={target} enabled={enabled} busy={busy || saving} onMake={() => onDecoys(true)} onRemove={() => onDecoys(false)} />}
    </article>
  );
}
