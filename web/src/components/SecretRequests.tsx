// The card where the owner types a secret the agent asked for (secret-request.md section 4). It comes from the `secretRequest` event of
// the conversation open here. The value goes to the daemon in one request as plain bytes and from there into the keyring; the field
// is emptied the moment it is sent, and nothing of it is kept in the page's state, storage or the event. The agent's name and reason
// are shown as its claim.
import { useEffect, useRef, useState } from "react";
import { api, ApiError } from "../api";
import { events } from "../events";
import { useStore } from "../store";
import "./root.css";

type Card = { id: string; sessionId: string; name: string; reason: string; replace: boolean };

export default function SecretRequests() {
  const active = useStore().activeSession;
  const [cards, setCards] = useState<Card[]>([]);
  useEffect(() => {
    return events.on((ev) => {
      if (ev.type !== "secretRequest") return;
      if (ev.state === "asked") setCards((cs) => [...cs.filter((c) => c.id !== ev.id), { id: ev.id, sessionId: ev.sessionId, name: ev.name, reason: ev.reason, replace: ev.replace }]);
      else setCards((cs) => cs.filter((c) => c.id !== ev.id));
    });
  }, []);
  const mine = cards.filter((c) => c.sessionId === active);
  if (mine.length === 0) return null;
  return (
    <div className="approvals">
      {mine.map((c) => (
        <SecretCard key={c.id} card={c} />
      ))}
    </div>
  );
}

function SecretCard({ card }: { card: Card }) {
  const field = useRef<HTMLInputElement>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const path = `/api/secret-request/${encodeURIComponent(card.id)}`;
  const fail = (e: unknown, words: string) => {
    // The daemon's errors are fixed words; they never hold what was typed.
    setError(e instanceof ApiError ? e.message : words);
    setBusy(false);
  };
  const store = async () => {
    const input = field.current;
    const value = input?.value ?? "";
    if (input) input.value = "";
    if (value.length < 6) {
      setError("Type the secret first: at least 6 characters.");
      return;
    }
    setBusy(true);
    try {
      await api.postText(path, value);
    } catch (e) {
      fail(e, "The secret could not be sent.");
    }
  };
  const dismiss = async () => {
    if (field.current) field.current.value = "";
    setBusy(true);
    try {
      await api.del(path);
    } catch (e) {
      fail(e, "The card could not be dismissed.");
    }
  };
  return (
    <form
      className="approval-card password-card secret-card"
      aria-label={`Secret ${card.name}`}
      onSubmit={(e) => {
        e.preventDefault();
        void store();
      }}
    >
      <div className="approval-title">The agent asks for a secret</div>
      <div className="approval-reason">
        The agent says it needs <b>{card.name}</b>: {card.reason}
      </div>
      <div className="approval-reason">
        These are the agent's own words. Type the secret only if you asked for work that needs it. It is kept in this machine's keyring; the agent gets a reference and never sees the value. A command you later allow to use it gets the value and can send it anywhere.
      </div>
      {card.replace && (
        <div className="password-wrong" role="alert">
          A secret with this name is already stored. Storing replaces it.
        </div>
      )}
      <input ref={field} className="password-field" type="password" autoComplete="off" spellCheck={false} aria-label="Secret" disabled={busy} autoFocus />
      {error && <div className="password-wrong">{error}</div>}
      <div className="approval-actions">
        <button className="primary" type="submit" disabled={busy}>
          {card.replace ? "Replace" : "Store"}
        </button>
        <button type="button" className="danger" disabled={busy} onClick={() => void dismiss()}>
          Dismiss
        </button>
      </div>
    </form>
  );
}
