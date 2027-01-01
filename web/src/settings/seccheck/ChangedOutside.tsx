// Shown while the settings file holds a list the owner did not save here (security-checks.md section 4): the checks are off until
// he confirms it.
import { useState } from "react";
import { GroupCard } from "../ui";
import { secApi, why } from "./api";

export default function ChangedOutside({ onDone }: { onDone: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const confirm = () => {
    setBusy(true);
    setError("");
    secApi
      .confirm()
      .then(onDone)
      .catch((e: unknown) => setError(why(e)))
      .finally(() => setBusy(false));
  };
  return (
    <GroupCard title="Confirm your list">
      <p className="ui-inline-bad" role="alert">
        The settings file was changed outside KAgent. Look at the list, then confirm.
      </p>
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
