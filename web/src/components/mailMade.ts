// The things the daemon's "made:" line of a mailbox reading names (mail-watch.md section 8), for MailMade.tsx.
export type Made = { kind: "ticket" | "reminder" | "memory"; name: string };

const SHAPES: [RegExp, Made["kind"]][] = [
  [/^ticket ([A-Z][A-Z0-9]{0,9}-[0-9]{1,9})$/, "ticket"],
  [/^reminder (task_[0-9a-f]{4,32})$/, "reminder"],
  [/^memory proposal ([a-z0-9][a-z0-9_-]{0,63})$/, "memory"],
];

/** The things the daemon's "made:" line names: the last line of the answer, or the one before "ended by:". */
export function madeOf(text: string): Made[] {
  // Only the daemon's own note of a reading: another note of an agent in such a conversation offers nothing.
  if (!/(^|\n)A mailbox watch read a message\. From /.test(text)) return [];
  const lines = text.trimEnd().split("\n");
  if (lines.at(-1)?.startsWith("ended by: ")) lines.pop();
  const line = lines.at(-1) ?? "";
  if (!line.startsWith("made: ")) return [];
  const made: Made[] = [];
  for (const part of line.slice(6).split(", ")) {
    for (const [shape, kind] of SHAPES) {
      const m = shape.exec(part);
      if (m) made.push({ kind, name: m[1] });
    }
  }
  return made;
}
