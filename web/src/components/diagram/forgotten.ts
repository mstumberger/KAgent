// A diagram the model made and did not place (diagrams.md section 3): a local model sometimes drops the marker line or writes it
// without its colons, and the owner would see no diagram. The page then draws it under the answer.
import type { Message } from "../../api";

/** The marker on a line of its own, the only form the page draws. */
const MARKER = /^::diagram\{\s*id\s*=\s*"([A-Za-z0-9_-]{1,64}\/[1-9][0-9]{0,2})"\s*\}$/;

/** The diagrams `text` places: markers on their own line, outside a code block. */
export function placed(text: string): string[] {
  const ids: string[] = [];
  let code = false;
  for (const line of text.split("\n")) {
    if (/^\s*(```|~~~)/.test(line)) code = !code;
    const id = code ? undefined : MARKER.exec(line.trim())?.[1];
    if (id) ids.push(id);
  }
  return ids;
}

/** A message that starts a turn: the owner's own, not a note of the daemon into the running one. */
const starts = (m: Message) => m.role === "user" && (m as { via?: string }).via !== "note";

/** By the index of the message to draw under (the last answer of its turn): the ids of the diagrams that turn made and no answer
 *  of it placed. The last turn counts only when it has ended: until then the marker may still come. */
export function forgottenDiagrams(messages: Message[], running: boolean): Map<number, string[]> {
  const under = new Map<number, string[]>();
  let made: string[] = [];
  let shown = new Set<string>();
  let answer = -1;
  const close = (end: number) => {
    const left = made.filter((id) => !shown.has(id));
    if (left.length) under.set(answer >= 0 ? answer : end, left);
    made = [];
    shown = new Set();
    answer = -1;
  };
  messages.forEach((m, i) => {
    if (starts(m)) close(i - 1);
    else if (m.role === "tool" && m.toolName === "diagram_show" && !m.isError) made.push(...placed(m.content));
    else if (m.role === "assistant" && m.content) {
      answer = i;
      for (const id of placed(m.content)) shown.add(id);
    }
  });
  if (!running) close(messages.length - 1);
  return under;
}
