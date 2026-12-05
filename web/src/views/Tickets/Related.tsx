// Related work of a ticket (tickets.md section 11): what the local stores hold that touches it, each with why. Read-only.
import { useEffect, useState } from "react";
import { ticketsApi, type RelatedWork } from "./api";

const KIND: Record<string, string> = { ticket: "Ticket", run: "Run", conversation: "Conversation", change: "Change" };

/** `stamp` changes when the ticket does, so the list is read again after an edit. */
export default function Related({ ticketKey, stamp }: { ticketKey: string; stamp: string }) {
  const [data, setData] = useState<{ key: string; work: RelatedWork } | null>(null);
  useEffect(() => {
    let live = true;
    ticketsApi.related(ticketKey).then(
      (work) => {
        if (live) setData({ key: ticketKey, work });
      },
      () => {
        // The daemon is away or the ticket is gone: no section.
      },
    );
    return () => {
      live = false;
    };
  }, [ticketKey, stamp]);
  const work = data && data.key === ticketKey ? data.work : null;
  if (!work || work.related.length === 0) return null;
  return (
    <section className="tk-field tk-related" aria-label="Related work">
      <span>Related work{work.truncated ? " (not all shown)" : ""}</span>
      <ul>
        {work.related.map((r) => (
          <li key={`${r.kind}:${r.id}`} data-kind={r.kind} data-id={r.id}>
            <span className="tk-by">{KIND[r.kind] ?? r.kind}</span> <strong>{r.kind === "ticket" ? r.id : ""}</strong> {r.title}
            {r.state ? <em> ({r.state.replace("_", " ")})</em> : null}
            <div className="tk-why">{r.why.join("; ")}</div>
          </li>
        ))}
      </ul>
    </section>
  );
}
