// Shown while the settings file holds a list the owner did not save here (security-checks.md section 4): the checks are off until
// he confirms it.
import { useState } from "react";
import { GroupCard } from "../ui";
import { secApi, why, type Pending } from "./api";

/** What a confirm switches on, in the words of the cards below. */
const switchedOn = (p: Pending) => {
  const on = [
    p.enabled && "security checks",
    p.cloudReports && "details of findings for a cloud model",
    p.thisPc && "watching this computer",
    p.watchedServers > 0 && `watching the logs of ${p.watchedServers} ${p.watchedServers === 1 ? "server" : "servers"}`,
  ].filter(Boolean);
  return on.length > 0 ? `After Confirm these are on: ${on.join(", ")}.` : "After Confirm every switch is off.";
};

export default function ChangedOutside({ revision, pending, onDone }: { revision: string; pending?: Pending; onDone: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const confirm = () => {
    setBusy(true);
    setError("");
    secApi
      .confirm(revision)
      .catch((e: unknown) => setError(why(e)))
      .finally(() => {
        setBusy(false);
        // After a refusal too: the list may be another one by now.
        onDone();
      });
  };
  return (
    <GroupCard title="Confirm your list">
      <p className="ui-inline-bad" role="alert">
        The settings file was changed outside KAgent. Look at the list, then confirm.
      </p>
      {pending && <p>{switchedOn(pending)}</p>}
      {error && (
        <p className="ui-inline-bad" role="alert">
          {error}
        </p>
      )}
      <div className="sc-actions">
        <button type="button" className="primary" disabled={busy} onClick={confirm}>
          Confirm
        </button>
      </div>
    </GroupCard>
  );
}
