// What a mailbox reading made, under its answer (mail-watch.md section 8): each thing with Open, and Delete for a ticket and a reminder.
// The names come from the daemon's own last line ("made: ticket IN-12, reminder task_1a2b3c4d"): the daemon marks such a line when the
// model wrote it, and a name that is not exactly of the daemon's shape gets no button.
import { use, useState } from "react";
import { api, ApiError } from "../api";
import { setPlace, setView, showView } from "../store";
import { madeOf, type Made } from "./mailMade";
import { OutsideText } from "./outsideText";
import { notify } from "./toasts";
import "./mailMade.css";

function open(made: Made) {
  if (made.kind === "memory") return showView("settings", "memory");
  setView(made.kind === "ticket" ? "tickets" : "tasks");
  if (made.kind === "ticket") setPlace(made.name);
}

const WORD: Record<Made["kind"], string> = { ticket: "Ticket", reminder: "Reminder", memory: "Memory proposal" };

function Thing({ made }: { made: Made }) {
  const [state, setState] = useState<"there" | "asked" | "busy" | "gone">("there");
  const del = () => {
    setState("busy");
    const path = made.kind === "ticket" ? `/api/tickets/${encodeURIComponent(made.name)}` : `/api/tasks/${encodeURIComponent(made.name)}`;
    api.del(path).then(
      () => setState("gone"),
      (e: unknown) => {
        notify(e instanceof ApiError ? e.message : "It could not be deleted.");
        setState("there");
      },
    );
  };
  const label = `${WORD[made.kind]} ${made.name}`;
  return (
    <li className="mail-made-thing" data-testid="mail-made">
      <span className={state === "gone" ? "mail-made-gone" : undefined}>{label}</span>
      {state === "gone" ? (
        <span className="muted">deleted</span>
      ) : (
        <>
          <button type="button" aria-label={`Open ${label}`} onClick={() => open(made)}>
            Open
          </button>
          {made.kind !== "memory" && state === "there" && (
            <button type="button" aria-label={`Delete ${label}`} onClick={() => setState("asked")}>
              Delete
            </button>
          )}
          {state !== "there" && made.kind !== "memory" && (
            <>
              <button type="button" className="danger" disabled={state === "busy"} aria-label={`Really delete ${label}`} onClick={del}>
                Really delete
              </button>
              <button type="button" disabled={state === "busy"} onClick={() => setState("there")}>
                Keep
              </button>
            </>
          )}
        </>
      )}
    </li>
  );
}

/** Under an answer of a mailbox watch's conversation; nothing anywhere else. */
export default function MailMade({ text }: { text: string }) {
  const outside = use(OutsideText);
  const made = outside ? madeOf(text) : [];
  if (made.length === 0) return null;
  return (
    <ul className="mail-made" aria-label="Made by this reading">
      {made.map((m) => (
        <Thing key={`${m.kind} ${m.name}`} made={m} />
      ))}
    </ul>
  );
}
