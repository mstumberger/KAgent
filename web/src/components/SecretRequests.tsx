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

// A card went away without the owner's Store or Dismiss (its time ran out, the list was loaded again). He may have been typing a
// secret into it, so the next card does not take the focus, however much later it comes: the rest of what he types must not land
// under another name. It holds until he puts the focus into a card himself or presses Store or Dismiss.
let leftAlone = false;

function SecretCard({ card }: { card: Card }) {
  const field = useRef<HTMLInputElement>(null);
  const acted = useRef(false);
  const act = () => {
    acted.current = true;
    leftAlone = false;
  };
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
    if (!typing && !leftAlone) field.current?.focus();
    return () => {
      if (!acted.current) leftAlone = true;
    };
  }, []);
  const fail = (e: unknown, words: string) => {
    // The daemon's errors are fixed words; they never hold what was typed.
    setError(e instanceof ApiError ? e.message : words);
    setBusy(false);
    // Nothing was done with the card: the owner may type again, and a card that then goes away by itself left him typing.
    acted.current = false;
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
    act();
    try {
      await api.postText(path, value);
    } catch (e) {
      fail(e, "The secret could not be sent.");
    }
  };
  const dismiss = async () => {
    if (field.current) field.current.value = "";
    setBusy(true);
    act();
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
        onFocus={() => {
          leftAlone = false;
        }}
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
