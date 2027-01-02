// The card where the owner types a secret the agent asked for (secret-request.md section 4). The cards are kept in `secretCards.ts`
// (the `secretRequest` event and the daemon's `hello`); shown is the one of the conversation open here. The value goes to the daemon in one request as plain bytes and from there into the keyring; the field
// is emptied the moment it is sent, and nothing of it is kept in the page's state, storage or the event. The agent's name and reason
// are shown as its claim.
import { useEffect, useRef, useState } from "react";
import { api, ApiError } from "../api";
import { useSecretCards, type SecretCard as Card } from "../secretCards";
import { useStore } from "../store";
import "./root.css";

export default function SecretRequests() {
  const active = useStore().activeSession;
  const cards = useSecretCards();
  const mine = cards.filter((c) => c.sessionId === active);
  if (mine.length === 0) return null;
  // One card at a time, the oldest: a second one that appears while the owner types does not move or take what he types.
  const first = mine[0];
  return (
    <div className="approvals">
      <SecretCard key={first.id} card={first} />
      {mine.length > 1 && (
        <div className="hint">
          {mine.length - 1} more{" "}
          {mine.length === 2 ? "secret is" : "secrets are"} asked for after this
          one.
        </div>
      )}
    </div>
  );
}

// When a card of this page last went away, and when the owner last pressed Store or Dismiss on one.
let goneAt = 0;
let actedAt = 0;
const SOON_MS = 3000;

function SecretCard({ card }: { card: Card }) {
  const field = useRef<HTMLInputElement>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const path = `/api/secret-request/${encodeURIComponent(card.id)}`;
  // The field takes the focus only when the owner is not typing somewhere: a card that appears in the middle of a message he
  // writes must not receive the rest of it.
  useEffect(() => {
    const at = document.activeElement;
    const typing =
      at instanceof HTMLElement &&
      (at.tagName === "INPUT" ||
        at.tagName === "TEXTAREA" ||
        at.tagName === "SELECT" ||
        at.isContentEditable);
    // Nor a card that takes the place of one that just went away by itself (its time ran out, the list was loaded again): the
    // owner may be in the middle of typing the other secret, and the rest of it must not land under this name.
    const now = Date.now();
    const follows = now - goneAt < SOON_MS && now - actedAt > SOON_MS;
    if (!typing && !follows) field.current?.focus();
    return () => {
      goneAt = Date.now();
    };
  }, []);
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
    actedAt = Date.now();
    try {
      await api.postText(path, value);
    } catch (e) {
      fail(e, "The secret could not be sent.");
    }
  };
  const dismiss = async () => {
    if (field.current) field.current.value = "";
    setBusy(true);
    actedAt = Date.now();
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
        These are the agent's own words. Type the secret only if you asked for
        work that needs it. It is kept in this machine's keyring; the agent gets
        a reference and never sees the value. A command you later allow to use
        it gets the value and can send it anywhere.
      </div>
      {card.replace && (
        <div className="password-wrong" role="alert">
          A secret with this name is already stored. Storing replaces it.
        </div>
      )}
      <input
        ref={field}
        className="password-field"
        type="password"
        autoComplete="off"
        spellCheck={false}
        aria-label="Secret"
        disabled={busy}
      />
      {error && <div className="password-wrong">{error}</div>}
      <div className="approval-actions">
        <button className="primary" type="submit" disabled={busy}>
          {card.replace ? "Replace" : "Store"}
        </button>
        <button
          type="button"
          className="danger"
          disabled={busy}
          onClick={() => void dismiss()}
        >
          Dismiss
        </button>
      </div>
    </form>
  );
}
