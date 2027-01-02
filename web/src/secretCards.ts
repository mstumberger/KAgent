// The secret cards that wait for the owner (secret-request.md section 4), kept outside any view: a card asked while another view is
// open, or before the page was loaded again, is still there when the conversation is shown. A card holds a name and a reason, never a value.
import { useSyncExternalStore } from "react";

export type SecretCard = {
  id: string;
  sessionId: string;
  name: string;
  reason: string;
  replace: boolean;
};

let cards: SecretCard[] = [];
const listeners = new Set<() => void>();

function put(next: SecretCard[]) {
  cards = next;
  listeners.forEach((l) => l());
}

/** The daemon's `secretRequest` event: `asked` adds the card, anything else takes it away (`failed`: the keyring refused the value
 * after the page was told it was taken; the caller says so). */
export function onSecretRequest(
  ev: SecretCard & { state: "asked" | "closed" | "failed" },
) {
  const rest = cards.filter((c) => c.id !== ev.id);
  put(
    ev.state === "asked"
      ? [
          ...rest,
          {
            id: ev.id,
            sessionId: ev.sessionId,
            name: ev.name,
            reason: ev.reason,
            replace: ev.replace,
          },
        ]
      : rest,
  );
}

/** The daemon's `hello`: exactly the cards that wait there now (none after a restart of the daemon). */
export function setSecretCards(waiting: SecretCard[] | undefined) {
  put(
    (waiting ?? []).map((c) => ({
      id: c.id,
      sessionId: c.sessionId,
      name: c.name,
      reason: c.reason,
      replace: c.replace,
    })),
  );
}

export function useSecretCards(): SecretCard[] {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => cards,
  );
}
