// What the desk does with a ticket, on its card and row (factory.md section 12.11): the daemon's word, shown.
import type { Ticket } from "./api";

function ordinal(n: number): string {
  const tail = n % 100 >= 11 && n % 100 <= 13 ? "th" : (["th", "st", "nd", "rd"][n % 10] ?? "th");
  return `${n}${tail}`;
}

export function deskText(d: NonNullable<Ticket["desk"]>): string {
  switch (d.phase) {
    case "queued":
      return d.position ? `queued ${ordinal(d.position)}` : "queued";
    case "planning":
      return "planning";
    case "planned":
      return "plan ready";
    case "building":
      return "building";
    case "built":
      return "build ended";
    case "held":
      return `held: ${d.reason}`;
  }
}

export default function DeskMark({ desk }: { desk: NonNullable<Ticket["desk"]> }) {
  return (
    <span className={`tk-mark ph-${desk.phase}`} data-phase={desk.phase} title={desk.reason || undefined}>
      {deskText(desk)}
    </span>
  );
}
