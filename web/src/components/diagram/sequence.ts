// The layout of a sequence (diagrams.md section 5): a pure function of the data and the width. Actors are columns, messages are
// rows of their own, so no label covers another; a column is as wide as the longest label over it needs in three lines.
import type { Message, Sequence } from "./data";
import { CELL, LINE, fit, widthOf, wrap } from "./text";

const PAD = 8;
const MIN_COL = 112;
/** A column is stretched up to this to fill the width; labels can make it wider. */
const FILL_COL = 220;
const LOOP_W = 26;
const LOOP_H = 18;
/** Room beside an actor box and beside a label. */
const GAP = 10;
const LABEL_LINES = 3;

export interface ActorBox { x: number; cx: number; w: number; label: string[]; sub: string[] }
export interface MessageRow {
  kind: Message["kind"];
  /** The lifelines the arrow runs between; `x1 === x2` is a self message. */
  x1: number;
  x2: number;
  /** Where the arrow is drawn: its own line, or the top of the loop. */
  y: number;
  lines: string[];
  labelX: number;
  /** The baseline of the first line of the label. */
  labelY: number;
  self: boolean;
  /** The row's own space. */
  top: number;
  bottom: number;
}
export interface SequenceLayout { width: number; headHeight: number; height: number; loopW: number; loopH: number; actors: ActorBox[]; rows: MessageRow[] }

export function layoutSequence(d: Sequence, width: number): SequenceLayout {
  const n = d.actors.length;
  const at = new Map(d.actors.map((a, i) => [a.id, i]));
  let col = Math.max(MIN_COL, Math.min(FILL_COL, Math.floor((width - 2 * PAD) / n)));
  for (const a of d.actors) col = Math.max(col, Math.ceil(fit(a.label, 8, LABEL_LINES) * CELL) + 2 * GAP + 4);
  for (const m of d.messages) {
    const span = Math.abs(at.get(m.from)! - at.get(m.to)!);
    if (span) col = Math.max(col, Math.ceil((fit(m.label, 8, LABEL_LINES) * CELL + 2 * GAP) / span));
  }
  const boxW = col - GAP;
  const inner = Math.floor((boxW - 10) / CELL);
  const actors = d.actors.map((a, i) => ({ x: PAD + i * col + GAP / 2, cx: PAD + i * col + col / 2, w: boxW, label: wrap(a.label, inner), sub: a.sub ? wrap(a.sub, inner) : [] }));
  const headHeight = 12 + Math.max(...actors.map((a) => (a.label.length + a.sub.length) * LINE)) + 10;

  let y = 6;
  let right = PAD * 2 + col * n;
  const rows: MessageRow[] = d.messages.map((m) => {
    const x1 = actors[at.get(m.from)!].cx;
    const x2 = actors[at.get(m.to)!].cx;
    const top = y;
    if (x1 === x2) {
      const lines = wrap(m.label, fit(m.label, 18, LABEL_LINES));
      const labelX = x1 + LOOP_W + 10;
      right = Math.max(right, labelX + Math.max(...lines.map(widthOf)) + PAD);
      y += Math.max(lines.length * LINE, LOOP_H) + 14;
      return { kind: m.kind, x1, x2, y: top + 6, lines, labelX, labelY: top + 17, self: true, top, bottom: y };
    }
    const lines = wrap(m.label, Math.floor((Math.abs(x2 - x1) - 2 * GAP) / CELL));
    const arrow = top + lines.length * LINE + 8;
    y = arrow + 12;
    return { kind: m.kind, x1, x2, y: arrow, lines, labelX: (x1 + x2) / 2, labelY: top + 12, self: false, top, bottom: y };
  });
  return { width: Math.ceil(right), headHeight, height: y + 10, loopW: LOOP_W, loopH: LOOP_H, actors, rows };
}

/** The messages as a numbered list: the drawing's text description. */
export function describeSequence(d: Sequence): string {
  const label = new Map(d.actors.map((a) => [a.id, a.label]));
  return d.messages
    .map((m, i) => `${i + 1}. ${label.get(m.from)} to ${label.get(m.to)}: ${m.label}${m.kind === "call" ? "" : m.kind === "fail" ? " (failed)" : ` (${m.kind})`}`)
    .join("\n");
}
