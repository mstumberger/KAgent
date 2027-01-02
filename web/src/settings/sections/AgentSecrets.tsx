// Settings -> Agent -> Secrets (secret-request.md section 7): the names of the secrets the owner typed for the agent. Never a value:
// the daemon has no route that returns one.
import { useCallback, useEffect, useState } from "react";
import { api, ApiError } from "../../api";
import type { SectionProps } from "../registry";
import { EmptyState, GroupCard, SectionPage } from "../ui";

type Kept = { name: string; ref: string };

export default function AgentSecrets({ title, description }: SectionProps) {
  const [secrets, setSecrets] = useState<Kept[] | null>(null);
  const [error, setError] = useState("");
  const load = useCallback(async () => {
    try {
      setSecrets((await api.get<{ secrets: Kept[] }>("/api/agent-secrets")).secrets);
      setError("");
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "The list could not be read.");
    }
  }, []);
  useEffect(() => {
    void load();
  }, [load]);
  const remove = async (name: string) => {
    try {
      await api.del(`/api/agent-secrets/${encodeURIComponent(name)}`);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : "The secret could not be deleted.");
    }
    void load();
  };
  return (
    <SectionPage title={title} description={description}>
      {error && (
        <div className="password-wrong" role="alert" data-testid="agent-secrets-error">
          {error}
        </div>
      )}
      {secrets !== null && secrets.length === 0 && <EmptyState title="No secrets" hint="When the agent needs a password or a token it asks on a card in the conversation. What you type there is listed here by name." />}
      {secrets !== null && secrets.length > 0 && (
        <GroupCard title="Kept in the keyring" description="The agent knows the names and never the values. A command gets a value only when you allow that command on its card.">
          <ul className="agent-secrets" data-testid="agent-secrets">
            {secrets.map((s) => (
              <li key={s.name}>
                <code>{s.ref}</code>
                <button className="danger" onClick={() => void remove(s.name)} aria-label={`Delete ${s.name}`}>
                  Delete
                </button>
              </li>
            ))}
          </ul>
        </GroupCard>
      )}
    </SectionPage>
  );
}
