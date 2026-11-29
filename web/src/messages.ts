// A reload of a session's history (the end of a turn) gives every message as a new object. The transcript memoises a message by
// identity, so the ones that did not change keep their old object (ui-performance.md section 3.1).
import type { Message } from "./api";

const same = (a: Message, b: Message) =>
  a.role === b.role && a.content === b.content && a.via === b.via && a.toolCallId === b.toolCallId && a.toolName === b.toolName && a.isError === b.isError
  && JSON.stringify(a.toolCalls) === JSON.stringify(b.toolCalls) && JSON.stringify(a.images) === JSON.stringify(b.images);

/** `next`, with the object of `old` in the place of every message that is the same; `old` itself when nothing changed. */
export function reuseMessages(old: Message[] | undefined, next: Message[]): Message[] {
  if (!old) return next;
  const out = next.map((m, i) => (i < old.length && same(old[i], m) ? old[i] : m));
  return out.length === old.length && out.every((m, i) => m === old[i]) ? old : out;
}
