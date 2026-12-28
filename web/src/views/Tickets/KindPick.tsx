// A ticket with no kind never starts (factory.md section 12.11): it says so, and one click gives it a kind. The daemon decides what that
// kind still needs; a click it refuses opens the ticket with its questions.
import type { Kind, Ticket } from "./api";

export const NO_KIND = "No kind: will not start";

const NAMES: Record<Exclude<Kind, "note">, string> = { project: "Work in a project", self: "KAgent itself", machine: "This computer" };

/** A ticket that waits to start and has no kind. */
export function noKind(t: Ticket): boolean {
  return !t.kind && (t.state === "backlog" || t.state === "todo");
}

/** The kinds a click may give: in the Inbox only this computer (the others need a project); KAgent itself only for its own project. */
function kindsFor(t: Ticket, isSelf: boolean): Exclude<Kind, "note">[] {
  if (t.project === null) return ["machine"];
  return isSelf ? ["project", "self", "machine"] : ["project", "machine"];
}

export default function KindPick({ ticket, isSelf, onPick }: { ticket: Ticket; isSelf: boolean; onPick: (t: Ticket, kind: Kind) => void }) {
  return (
    <span className="tk-nokind" onClick={(e) => e.stopPropagation()} onKeyDown={(e) => e.stopPropagation()}>
      <span className="tk-nokind-why">{NO_KIND}</span>
      <span className="tk-nokind-pick" role="group" aria-label={`Kind of ${ticket.key}`}>
        {kindsFor(ticket, isSelf).map((k) => (
          <button key={k} type="button" data-kind={k} onClick={() => onPick(ticket, k)}>
            {NAMES[k]}
          </button>
        ))}
      </span>
    </span>
  );
}
