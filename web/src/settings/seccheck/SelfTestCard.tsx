// The self test of the checks (security-checks.md sections 10 and 22.3): each check on examples the daemon builds, no target is touched.
// Its lines are the daemon's own and are drawn as text.
import { useState } from "react";
import { GroupCard } from "../ui";
import { secApi, why } from "./api";

export default function SelfTestCard() {
  const [busy, setBusy] = useState(false);
  const [lines, setLines] = useState<string[]>([]);
  const [error, setError] = useState("");
  const run = async () => {
    setBusy(true);
    setError("");
    setLines([]);
    try {
      setLines((await secApi.selftest()).lines);
    } catch (e: unknown) {
      setError(why(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <GroupCard title="Self test" description="Tries every check on built examples: one it must find and one it must not. Nothing on your list is touched.">
      <div className="sc-actions">
        <button type="button" disabled={busy} onClick={() => void run()}>
          {busy ? "Testing..." : "Run the self test"}
        </button>
      </div>
      <div role="status">
        {lines.length > 0 && (
          <ul className="sc-selftest">
            {lines.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        )}
      </div>
      {error && (
        <p className="ui-inline-bad" role="alert">
          {error}
        </p>
      )}
    </GroupCard>
  );
}
