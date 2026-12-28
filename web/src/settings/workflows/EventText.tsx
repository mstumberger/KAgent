// The record of an event as plain text, one line per field (triggers.md section 3): strangers wrote it, so nothing of it is a link, a
// picture or markup.
import type { EventRecord } from "./triggersApi";
import "./event.css";

export default function EventText({ event }: { event: EventRecord }) {
  const lines = Object.entries(event).map(([field, value]) => `${field}: ${Array.isArray(value) ? value.join(", ") : String(value)}`);
  return <pre className="wf-event">{lines.join("\n")}</pre>;
}
