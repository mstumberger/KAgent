// The card where the owner types the password of a PDF (ocr.md section 12.10). It comes from the `documentPassword` event of the
// conversation open here; the password goes in one request to the daemon, which hands it to the reader of this machine for this one
// read. The field is emptied the moment it is sent, and nothing of it is kept in the page's state, storage or the event.
import { useEffect, useRef, useState } from "react";
import { api, ApiError } from "../api";
import { events } from "../events";
import { useStore } from "../store";
import "./root.css";

type Card = { id: string; sessionId: string; name: string; attempt: number; tries: number };

export default function DocumentPasswords() {
  const active = useStore().activeSession;
  const [cards, setCards] = useState<Card[]>([]);
  useEffect(() => {
    return events.on((ev) => {
      if (ev.type !== "documentPassword") return;
      if (ev.state === "asked") setCards((cs) => [...cs.filter((c) => c.id !== ev.id), { id: ev.id, sessionId: ev.sessionId, name: ev.name, attempt: ev.attempt, tries: ev.tries }]);
      else setCards((cs) => cs.filter((c) => c.id !== ev.id));
    });
  }, []);
  const mine = cards.filter((c) => c.sessionId === active);
  if (mine.length === 0) return null;
  return (
    <div className="approvals">
      {mine.map((c) => (
        <PasswordCard key={c.id} card={c} />
      ))}
    </div>
  );
}

function PasswordCard({ card }: { card: Card }) {
  const field = useRef<HTMLInputElement>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const send = async (cancel: boolean) => {
    const input = field.current;
    const password = input?.value ?? "";
    if (input) input.value = "";
    if (!cancel && password === "") {
      setError("Type the password first.");
      return;
    }
    setBusy(true);
    try {
      await api.post(`/api/document-password/${encodeURIComponent(card.id)}`, cancel ? { cancel: true } : { password });
    } catch (e) {
      // The daemon's errors are fixed words; they never hold what was typed.
      setError(e instanceof ApiError ? e.message : "The password could not be sent.");
      setBusy(false);
    }
  };
  return (
    <form
      className="approval-card password-card"
      aria-label={`Password for ${card.name}`}
      onSubmit={(e) => {
        e.preventDefault();
        void send(false);
      }}
    >
      <div className="approval-title">Password for {card.name}</div>
      <div className="approval-reason">
        This PDF has a password. Type it here to read it: the password goes to the reader on this machine for this one read and is kept nowhere; the model never sees it. The text of the document is kept in this conversation and sent to its model like any other document. The reader runs on this machine with your rights.
      </div>
      {card.attempt > 1 && (
        <div className="password-wrong" role="alert">
          The password was wrong. Try {card.attempt} of {card.tries}.
        </div>
      )}
      <input ref={field} className="password-field" type="password" autoComplete="off" spellCheck={false} aria-label="Password" disabled={busy} autoFocus />
      {error && <div className="password-wrong">{error}</div>}
      <div className="approval-actions">
        <button className="primary" type="submit" disabled={busy}>
          Open
        </button>
        <button type="button" className="danger" disabled={busy} onClick={() => void send(true)}>
          Cancel
        </button>
      </div>
    </form>
  );
}
