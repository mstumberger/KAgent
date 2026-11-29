// Settings -> Agents: what waits for you, and what the agents asked lately. The agent's words are plain text, marked as its claim.
import { GroupCard } from "../ui";
import Approvals from "../../components/Approvals";
import { useStore } from "../../store";
import { when } from "./format";
import type { AgentsView } from "./api";

export function WaitingCard({ view }: { view: AgentsView | null }) {
  const cards = useStore().approvals.filter((a) => a.agent);
  const waiting = (view?.proposals ?? []).filter((p) => p.state === "pending_approval" || p.state === "approved");
  return (
    <GroupCard title="Waiting for you" description="What an agent asked for and you have not answered. Answer on its card: nothing runs before you allow it.">
      {cards.length > 0 && <Approvals />}
      {waiting.length === 0 && cards.length === 0 && <p className="hint">Nothing waits.</p>}
      <ul className="ag-proposals" aria-label="Proposals">
        {(view?.proposals ?? []).slice(0, 10).map((p) => (
          <li key={p.id} className="ag-proposal" data-proposal={p.id}>
            <span>
              {p.token}: {p.calls.map((c) => c.summary).join("; ")}
            </span>
            <span className="hint">
              {p.state.replace("_", " ")}
              {p.via ? ` (${p.via})` : ""}, {when(p.createdAt)}. The agent says: <q className="ag-says">{p.reason}</q>
            </span>
          </li>
        ))}
      </ul>
    </GroupCard>
  );
}

export function RecentCard({ view }: { view: AgentsView | null }) {
  const recent = view?.recent ?? [];
  return (
    <GroupCard title="Recent requests" description="Every request of an agent is also in the audit log, with the name of its token.">
      {recent.length === 0 ? (
        <p className="hint">No request yet since KAgent started.</p>
      ) : (
        <table className="ag-recent" aria-label="Recent requests">
          <tbody>
            {recent.slice(0, 15).map((r, i) => (
              <tr key={`${r.ts}-${i}`}>
                <td>{when(r.ts)}</td>
                <td>{r.token}</td>
                <td>
                  <code>{r.route.replace("/api/agent/", "")}</code>
                </td>
                <td className={r.status >= 400 ? "ag-bad" : ""}>{r.status}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </GroupCard>
  );
}
