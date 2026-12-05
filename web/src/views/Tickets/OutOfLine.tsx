// "Out of line" (tickets.md section 12): a ticket this one is linked to changed. The owner accepts the change (a note that quotes it)
// or dismisses the mark; nothing else about the ticket changes.
import { useState } from "react";
import { errorMessage, type Mark } from "./api";

interface Props {
  marks: Mark[];
  onAlign: (mark: string, action: "accept" | "dismiss") => Promise<void>;
  onOpenTicket?: (key: string) => void;
}

export default function OutOfLine({ marks, onAlign, onOpenTicket }: Props) {
  const [error, setError] = useState("");
  if (marks.length === 0) return null;
  const go = (id: string, action: "accept" | "dismiss") => {
    onAlign(id, action).then(
      () => setError(""),
      (e) => setError(errorMessage(e)),
    );
  };
  return (
    <section className="tk-ool-block" aria-label="Out of line">
      <span className="tk-ool-head">Out of line</span>
      {error && <div className="tk-error" role="alert">{error}</div>}
      <ul>
        {marks.map((m) => (
          <li key={m.id} data-mark={m.id}>
            <span>
              From{" "}
              {onOpenTicket ? (
                <button type="button" className="tk-linkbtn tk-ool-src" onClick={() => onOpenTicket(m.source)}>{m.source}</button>
              ) : (
                <strong>{m.source}</strong>
              )}
              : {m.what} <time dateTime={m.at}>{new Date(m.at).toLocaleString()}</time>
            </span>
            <span className="tk-ool-actions">
              <button type="button" aria-label={`Accept the change from ${m.source} (${m.kind})`} onClick={() => go(m.id, "accept")}>Accept</button>
              <button type="button" aria-label={`Dismiss the change from ${m.source} (${m.kind})`} onClick={() => go(m.id, "dismiss")}>Dismiss</button>
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}
