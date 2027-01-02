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

/** The history `answer` with the messages `late` whose events arrived while it was on its way. Messages have no id: the answer ends with none, some or
 * all of the late ones (the daemon stores a message before it sends the event), so they are looked for at its end, past the first `known` messages. */
export function withLate(answer: Message[], late: Message[], known?: number): Message[] {
  if (late.length === 0) return answer;
  for (let at = known ?? Math.max(0, answer.length - late.length); at < answer.length; at++) {
    const end = answer.slice(at);
    if (late.every((m, i) => i >= end.length || same(m, end[i]))) return [...answer, ...late.slice(end.length)];
  }
  return [...answer, ...late];
}
