// The layout of a waterfall (diagrams.md section 5): a pure function of the data and the width. A row per span, children under
// their parent by start; one linear axis with 1/2/5 ticks. The total is the wall clock from the first start to the last end.
import type { Span, SpanStatus, Unit, Waterfall } from "./data";
import { CELL, LINE, fit, widthOf, wrap } from "./text";

const PAD = 8;
const MIN_PLOT = 240;
const INDENT = 14;
/** Deeper than this is drawn at this depth: the name keeps its room. */
const MAX_INDENT_DEPTH = 8;
const NAME_LINES = 3;
const BAR_MIN = 2;
const TICK_MIN_GAP = 90;
export const AXIS_HEIGHT = 40;

export interface SpanRow {
  name: string[];
  nameX: number;
  top: number;
  height: number;
  barX: number;
  barW: number;
  /** Has children: drawn as an outline. */
  parent: boolean;
  status: SpanStatus;
  /** The end is not there yet: drawn open. */
  open: boolean;
  duration: string;
  durationX: number;
  /** For a screen reader: the span, its times and its status in words. */
  words: string;
}
export interface Tick { x: number; label: string }
export interface WaterfallLayout { width: number; headHeight: number; height: number; plotX: number; plotW: number; total: string; ticks: Tick[]; rows: SpanRow[] }

const UNIT_LABEL: Record<Unit, string> = { us: "µs", ms: "ms", s: "s" };

/** A number of the unit, to about three figures. */
export function formatTime(value: number, unit: Unit): string {
  const digits = Math.abs(value) >= 100 ? 0 : Math.abs(value) >= 10 ? 1 : Math.abs(value) >= 0.01 || value === 0 ? 2 : 6;
  return `${Number(value.toFixed(digits))} ${UNIT_LABEL[unit]}`;
}

/** A point on the axis, with as many decimals as `step` needs: neighbours never read the same. */
export function formatPoint(value: number, step: number, unit: Unit): string {
  const digits = Math.min(12, Math.max(0, -Math.floor(Math.log10(step) + 1e-9)));
  return `${Number(value.toFixed(digits))} ${UNIT_LABEL[unit]}`;
}

/** The next 1, 2 or 5 times a power of ten, at or above `raw`. */
export function niceStep(raw: number): number {
  const power = 10 ** Math.floor(Math.log10(raw));
  return [1, 2, 5, 10].map((k) => k * power).find((s) => s >= raw * 0.999999)!;
}

/** Seconds as a reader says them: "12 s", "4 min 9 s", "1 h 12 min". */
export function formatClock(seconds: number): string {
  const all = Math.round(seconds);
  if (all >= 3600) {
    const minutes = Math.round(all / 60);
    const rest = minutes % 60;
    return rest ? `${Math.floor(minutes / 60)} h ${rest} min` : `${minutes / 60} h`;
  }
  if (all >= 60) return all % 60 ? `${Math.floor(all / 60)} min ${all % 60} s` : `${all / 60} min`;
  return `${all} s`;
}

const CLOCK_STEPS = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 21600, 43200, 86400];

/** The next step of a clock at or above `raw` seconds; past a day, whole days. */
export function clockStep(raw: number): number {
  return CLOCK_STEPS.find((s) => s >= raw * 0.999999) ?? niceStep(raw / 86400) * 86400;
}

/** The spans in the order of the rows: each followed by its children, siblings by start (the order given for equal starts). */
export function order(spans: Span[]): { span: Span; depth: number; parent: boolean }[] {
  const children = new Map<string, Span[]>();
  const roots: Span[] = [];
  for (const s of spans) {
    if (s.parent === undefined) roots.push(s);
    else children.set(s.parent, [...(children.get(s.parent) ?? []), s]);
  }
  const byStart = (a: Span, b: Span) => a.start - b.start;
  const out: { span: Span; depth: number; parent: boolean }[] = [];
  // A stack, not recursion: the depth is the data's.
  const stack = [...roots].sort(byStart).reverse().map((span) => ({ span, depth: 0 }));
  while (stack.length) {
    const { span, depth } = stack.pop()!;
    const own = children.get(span.id) ?? [];
    out.push({ span, depth, parent: own.length > 0 });
    for (const child of [...own].sort(byStart).reverse()) stack.push({ span: child, depth: depth + 1 });
  }
  return out;
}

const PREFIX: Record<SpanStatus, string> = { ok: "", error: "✕ ", cancelled: "⊘ ", running: "at least " };
const WORDS: Record<SpanStatus, string> = { ok: "ok", error: "failed", cancelled: "cancelled", running: "still running" };

export function layoutWaterfall(d: Waterfall, width: number): WaterfallLayout {
  const first = Math.min(...d.spans.map((s) => s.start));
  const last = Math.max(d.now ?? 0, ...d.spans.map((s) => s.end ?? s.start));
  const length = (v: number) => (d.clock ? formatClock(v) : formatTime(v, d.unit));
  const point = (v: number, step: number) => (d.clock ? formatClock(v) : formatPoint(v, step, d.unit));
  const ordered = order(d.spans).map((o) => {
    const indent = Math.min(o.depth, MAX_INDENT_DEPTH) * INDENT;
    const name = wrap(o.span.name, fit(o.span.name, 24, NAME_LINES));
    const end = o.span.end ?? last;
    const took = length(end - o.span.start);
    return { ...o, indent, name, end, took, duration: PREFIX[o.span.status] + took };
  });
  const nameW = Math.ceil(Math.max(90, ...ordered.map((o) => o.indent + Math.max(...o.name.map(widthOf)))) + 2 * CELL);
  const durationW = Math.ceil(Math.max(...ordered.map((o) => widthOf(o.duration))) + 2 * CELL);
  let plotW = Math.max(MIN_PLOT, width - 2 * PAD - nameW - durationW);
  // Never narrower than the numbers can tell apart, so the step is never lost in them.
  const range = last === first ? Math.max(1, last * 1e-9) : Math.max(last - first, 1e-9, last * 1e-9);
  // As many ticks as fit with their labels; how long a label is depends on the step.
  let parts = Math.max(2, Math.floor(plotW / TICK_MIN_GAP));
  let step: number, lo: number, hi: number;
  for (; ; parts--) {
    step = d.clock ? clockStep(range / parts) : niceStep(range / parts);
    lo = Math.floor(first / step) * step;
    hi = Math.ceil((first + range) / step) * step;
    if (hi <= lo) hi = lo + step;
    const labelW = Math.max(widthOf(point(lo, step)), widthOf(point(hi, step)), widthOf(point(lo + step, step)), d.clock ? widthOf(point(hi - step, step)) : 0);
    const needed = ((labelW + 2 * CELL) * (hi - lo)) / step;
    if (parts > 1 && needed > plotW) continue;
    plotW = Math.max(plotW, needed);
    break;
  }
  const plotX = PAD + nameW;
  const x = (v: number) => plotX + ((v - lo) / (hi - lo)) * plotW;
  const ticks: Tick[] = [];
  const count = Math.round((hi - lo) / step);
  for (let k = 0; k <= count; k++) ticks.push({ x: x(lo + k * step), label: point(lo + k * step, step) });

  let y = 4;
  const rows: SpanRow[] = ordered.map((o) => {
    const height = Math.max(LINE, o.name.length * LINE) + 7;
    const top = y;
    y += height;
    const barX = x(o.span.start);
    // A running span with nothing after it still shows a bar.
    const barW = Math.max(o.span.end === undefined ? 12 : BAR_MIN, x(o.end) - barX);
    const ends = o.span.end === undefined ? "no end yet" : `end ${point(o.span.end, step / 100)}`;
    return {
      name: o.name, nameX: PAD + o.indent, top, height, barX, barW, parent: o.parent, status: o.span.status,
      open: o.span.status === "running", duration: o.duration, durationX: barX + barW + 6,
      words: `${o.span.name}: ${d.clock && o.span.status === "running" ? "not over yet" : WORDS[o.span.status]}, start ${point(o.span.start, step / 100)}, ${ends}, took ${o.span.status === "running" ? "at least " : ""}${o.took}`,
    };
  });
  const running = d.spans.some((s) => s.status === "running");
  const lastLabel = widthOf(ticks[ticks.length - 1].label) / 2;
  return {
    width: Math.ceil(Math.max(plotX + plotW + Math.max(durationW, lastLabel) + PAD, ...rows.map((r) => r.durationX + widthOf(r.duration) + PAD))),
    headHeight: AXIS_HEIGHT,
    height: y + 8,
    plotX,
    plotW,
    total: `total ${running ? "at least " : ""}${length(last - first)}`,
    ticks,
    rows,
  };
}

/** The spans with their times: the drawing's text description. */
export function describeWaterfall(layout: WaterfallLayout): string {
  return [layout.total, ...layout.rows.map((r, i) => `${i + 1}. ${r.words}`)].join("\n");
}
