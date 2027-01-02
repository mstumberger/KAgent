// The layout of a sequence (diagrams.md section 5): a pure function of the data and the width. Actors are columns, messages are
// rows of their own, so no label covers another; a column is as wide as the longest label over it needs in three lines.
import type { Mark, Message, Sequence } from "./data";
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
/** A note's box or a block's band. */
export interface MarkRow { kind: Mark["kind"]; x: number; y: number; w: number; h: number; lines: string[] }
export interface SequenceLayout { width: number; headHeight: number; height: number; loopW: number; loopH: number; actors: ActorBox[]; rows: MessageRow[]; marks: MarkRow[] }

/** Room inside a note and a band, and how far a block moves its own inside. */
const PADX = 7;
const STEP = 10;
/** A note beside an actor or over one: the cells of its lines, before it takes more than three. */
const NOTE_CELLS = 22;

/** Where a note stands and its lines, with the first actor's column at 0. */
function noteBox(m: Mark, centre: (id: string) => number) {
  const [a, b] = (m.actors ?? []).map(centre);
  const between = b === undefined ? 0 : Math.abs(b - a);
  const lines = wrap(m.text, fit(m.text, Math.max(NOTE_CELLS, Math.floor(between / CELL)), LABEL_LINES));
  const text = Math.ceil(Math.max(...lines.map(widthOf))) + 2 * PADX;
  const w = b === undefined ? text : Math.max(text, between + 40);
  const x = m.side === "left" ? a - GAP - w : m.side === "right" ? a + GAP : (a + (b ?? a)) / 2 - w / 2;
  return { x, w, lines };
}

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
  // A note left of the first actor, or wide over it, moves everything to the right.
  const centre = (id: string) => at.get(id)! * col + col / 2;
  const notes = new Map((d.marks ?? []).flatMap((m) => (m.kind === "note" ? [[m, noteBox(m, centre)] as const] : [])));
  const shift = Math.max(0, ...[...notes.values()].map((b) => -b.x));
  const inner = Math.floor((boxW - 10) / CELL);
  const actors = d.actors.map((a, i) => ({ x: PAD + shift + i * col + GAP / 2, cx: PAD + shift + i * col + col / 2, w: boxW, label: wrap(a.label, inner), sub: a.sub ? wrap(a.sub, inner) : [] }));
  const headHeight = 12 + Math.max(...actors.map((a) => (a.label.length + a.sub.length) * LINE)) + 10;

  let y = 6;
  let right = PAD * 2 + shift + col * n;
  for (const b of notes.values()) right = Math.max(right, PAD * 2 + shift + b.x + b.w);
  const marks: MarkRow[] = [];
  const wide = right;
  let depth = 0;
  let next = 0;
  /** The marks that stand before message `i`, each below what is there. */
  const place = (i: number) => {
    for (; d.marks && next < d.marks.length && d.marks[next].before <= i; next++) {
      const m = d.marks[next];
      const note = notes.get(m);
      if (note) {
        const h = note.lines.length * LINE + 8;
        marks.push({ kind: m.kind, x: PAD + shift + note.x, y: y + 2, w: note.w, h, lines: note.lines });
        y += h + 8;
        continue;
      }
      if (m.kind === "close") depth--;
      const level = m.kind === "part" ? depth - 1 : depth;
      if (m.kind === "open") depth++;
      const lines = wrap(m.text, Math.floor((wide - 2 * PAD - 2 * level * STEP - 2 * PADX) / CELL));
      const h = lines.length * LINE + 6;
      // The width is set when every row is known.
      marks.push({ kind: m.kind, x: PAD + level * STEP, y: y + 2, w: level, h, lines });
      y += h + 8;
    }
  };
  const rows: MessageRow[] = d.messages.map((m, i) => {
    place(i);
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
  place(d.messages.length);
  const full = Math.ceil(right);
  for (const m of marks) if (m.kind !== "note") m.w = full - 2 * PAD - 2 * m.w * STEP;
  return { width: full, headHeight, height: y + 10, loopW: LOOP_W, loopH: LOOP_H, actors, rows, marks };
}

/** The messages as a numbered list: the drawing's text description. */
export function describeSequence(d: Sequence): string {
  const label = new Map(d.actors.map((a) => [a.id, a.label]));
  const out: string[] = [];
  let next = 0;
  const marked = (i: number) => {
    for (; d.marks && next < d.marks.length && d.marks[next].before <= i; next++) {
      const m = d.marks[next];
      const where = m.side === "over" ? "over" : `${m.side} of`;
      out.push(m.kind === "note" ? `Note ${where} ${(m.actors ?? []).map((a) => label.get(a)).join(" and ")}: ${m.text}` : `[${m.text}]`);
    }
  };
  d.messages.forEach((m, i) => {
    marked(i);
    out.push(`${i + 1}. ${label.get(m.from)} to ${label.get(m.to)}: ${m.label}${m.kind === "call" ? "" : m.kind === "fail" ? " (failed)" : ` (${m.kind})`}`);
  });
  marked(d.messages.length);
  return out.join("\n");
}
