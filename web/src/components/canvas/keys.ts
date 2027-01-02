// The keys of the canvas that are ours (flow-canvas.md section 9), and what a wire by keyboard may be aimed at. Pure.
export type Command = "undo" | "redo" | "delete" | "wire";

export interface Pressed { key: string; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean }

/** What a key asks of the canvas; `typing`: it was typed in a field, and is the field's. */
export function commandOf(e: Pressed, typing: boolean): Command | null {
  if (typing || e.altKey) return null;
  if (e.ctrlKey || e.metaKey) return e.key.toLowerCase() === "z" ? (e.shiftKey ? "redo" : "undo") : null;
  if (e.key === "Delete" || e.key === "Backspace") return "delete";
  return e.key.toLowerCase() === "w" ? "wire" : null;
}

/** The choices of "Wire from <node> to": every other node, and the node itself where the caller's rule allows a wire to itself. */
export const wireTargets = <N extends { id: string }>(nodes: N[], from: string, rule?: (source: string, target: string) => string | null): N[] =>
  nodes.filter((n) => n.id !== from || rule?.(from, from) === null);
