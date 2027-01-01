// The checker of a flow layout (docs/specs/diagrams.md section 9.2). Test code, not part of the page. It works only on the data and the
// result and knows nothing about how the layout is made: it imports types, nothing else.
import type { Box, Flow, FlowLayout, Point } from "../../web/src/components/diagram/flow/types";

export type Rule =
  | "missing" | "notFinite" | "outside" | "nodeOverlap" | "groupOverlap" | "labelOverlap" | "labelOnNode" | "labelOnFrame" | "lineThroughNode"
  | "lineUnderLabel" | "labelOffLine" | "sharedRun" | "slanted" | "looseEnd" | "nearCorner" | "wrongGroup" | "text";
export interface Report { broken: { rule: Rule; what: string }[]; crossings: number; bends: number; smallSteps: number; titleHits: number }

type Piece = [Point, Point];
const pieces = (points: Point[]): Piece[] => points.slice(1).map((q, k) => [points[k], q]);
const overlap = (a: Box, b: Box) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
const contains = (a: Box, b: Box) => a.x <= b.x && a.y <= b.y && a.x + a.w >= b.x + b.w && a.y + a.h >= b.y + b.h;

/** Does any part of the piece lie inside the box (its border does not count)? Clips the piece against the four sides. */
export function passes([p, q]: Piece, b: Box): boolean {
  let from = 0;
  let to = 1;
  for (const [d, room] of [[p.x - q.x, p.x - b.x], [q.x - p.x, b.x + b.w - p.x], [p.y - q.y, p.y - b.y], [q.y - p.y, b.y + b.h - p.y]]) {
    if (d === 0) {
      if (room <= 0) return false;
    } else if (d < 0) from = Math.max(from, room / d);
    else to = Math.min(to, room / d);
  }
  return from < to;
}

/** A kind may cut the corners of its node (section 9.3), so a line that ends above or below keeps away from them. */
const CORNER = 10;
/** Two pieces closer than this beside each other look like one line. */
const SAME = 3;
/** How far two pieces run side by side closer than `SAME`, or the point where they meet. */
export function meet([a, b]: Piece, [c, d]: Piece): { run: number } | { at: Point } | null {
  const r = { x: b.x - a.x, y: b.y - a.y };
  const s = { x: d.x - c.x, y: d.y - c.y };
  const length = Math.hypot(r.x, r.y);
  const other = Math.hypot(s.x, s.y);
  if (!length || !other) return null;
  const cross = r.x * s.y - r.y * s.x;
  if (Math.abs(cross) < 1e-3 * length * other) {
    if (Math.abs((c.x - a.x) * r.y - (c.y - a.y) * r.x) / length >= SAME) return null;
    const along = [c, d].map((p) => ((p.x - a.x) * r.x + (p.y - a.y) * r.y) / length).sort((x, y) => x - y);
    return { run: Math.max(0, Math.min(length, along[1]) - Math.max(0, along[0])) };
  }
  const t = ((c.x - a.x) * s.y - (c.y - a.y) * s.x) / cross;
  const u = ((c.x - a.x) * r.y - (c.y - a.y) * r.x) / cross;
  return t < 0 || t > 1 || u < 0 || u > 1 ? null : { at: { x: a.x + t * r.x, y: a.y + t * r.y } };
}

/** Is `end` on the border of `b`, with the line coming from outside, square to that side? `next` is the point before it. */
function onBorder(end: Point, next: Point, b: Box): boolean {
  const inX = end.x > b.x && end.x < b.x + b.w;
  const inY = end.y > b.y && end.y < b.y + b.h;
  return (inX && next.x === end.x && ((end.y === b.y && next.y < end.y) || (end.y === b.y + b.h && next.y > end.y)))
    || (inY && next.y === end.y && ((end.x === b.x && next.x < end.x) || (end.x === b.x + b.w && next.x > end.x)));
}

export function checkFlow(flow: Flow, l: FlowLayout): Report {
  const report: Report = { broken: [], crossings: 0, bends: 0, smallSteps: 0, titleHits: 0 };
  const bad = (rule: Rule, what: string) => { report.broken.push({ rule, what }); };
  const nodes = new Map(l.nodes.map((n) => [n.id, n]));
  const edges = new Map(l.edges.map((e) => [e.index, e]));
  const frames = new Map(l.groups.map((g) => [g.id, g]));
  const names = new Set(flow.nodes.flatMap((n) => (n.group ? [n.group] : [])));

  // everything is there once, with its text
  if (l.nodes.length !== flow.nodes.length || l.edges.length !== flow.edges.length || l.groups.length !== names.size) bad("missing", "the counts differ");
  for (const n of flow.nodes) if (!nodes.has(n.id)) bad("missing", `node ${n.id}`);
  for (const g of names) if (!frames.has(g)) bad("missing", `group ${g}`);
  const squeezed = (s: string) => s.replace(/\s+/g, "");
  const says = (text: string | undefined, lines: string[], what: string) => {
    if (squeezed(lines.join("")) !== squeezed(text ?? "") || lines.length > 3) bad("text", what);
  };
  for (const n of flow.nodes) {
    says(n.label, nodes.get(n.id)?.lines ?? [], `label of ${n.id}`);
    says(n.sub, nodes.get(n.id)?.subLines ?? [], `second line of ${n.id}`);
  }
  for (const g of l.groups) says(g.id, g.title.lines, `name of ${g.id}`);

  // finite and inside the picture
  const boxes: Box[] = [...l.nodes, ...l.groups, ...l.groups.map((g) => g.title), ...l.edges.flatMap((e) => (e.label ? [e.label] : []))];
  const all = [...boxes, ...l.edges.flatMap((e) => e.points.map((p) => ({ ...p, w: 0, h: 0 })))];
  if (![l.width, l.height, ...all.flatMap((b) => [b.x, b.y, b.w, b.h])].every(Number.isFinite) || boxes.some((b) => b.w <= 0 || b.h <= 0)) bad("notFinite", "a number");
  if (!all.every((b) => contains({ x: 0, y: 0, w: l.width, h: l.height }, b))) bad("outside", "something");

  // boxes
  l.nodes.forEach((a, i) => l.nodes.slice(i + 1).forEach((b) => { if (overlap(a, b)) bad("nodeOverlap", `${a.id} and ${b.id}`); }));
  l.groups.forEach((a, i) => l.groups.slice(i + 1).forEach((b) => { if (overlap(a, b)) bad("groupOverlap", `${a.id} and ${b.id}`); }));
  for (const g of l.groups) {
    if (!contains(g, g.title)) bad("wrongGroup", `the name of ${g.id} is outside`);
    for (const n of flow.nodes) {
      const b = nodes.get(n.id);
      if (b && (n.group === g.id ? !contains(g, b) : overlap(g, b))) bad("wrongGroup", `${n.id} and ${g.id}`);
      if (b && overlap(g.title, b)) bad("labelOnNode", `the name of ${g.id} on ${n.id}`);
    }
  }
  const labelled = l.edges.filter((e) => e.label);
  labelled.forEach((e, i) => {
    for (const n of l.nodes) if (overlap(e.label!, n)) bad("labelOnNode", `${e.index} on ${n.id}`);
    for (const f of labelled.slice(i + 1)) if (overlap(e.label!, f.label!)) bad("labelOverlap", `${e.index} and ${f.index}`);
    for (const g of l.groups) {
      if (overlap(e.label!, g) && !contains(g, e.label!)) bad("labelOnFrame", `${e.index} on ${g.id}`);
      if (overlap(e.label!, g.title)) bad("labelOverlap", `${e.index} and the name of ${g.id}`);
    }
    for (const f of l.edges) if (f !== e && pieces(f.points).some((p) => passes(p, e.label!))) bad("lineUnderLabel", `${f.index} under ${e.index}`);
    const near = { x: e.label!.x - 6, y: e.label!.y - 6, w: e.label!.w + 12, h: e.label!.h + 12 };
    if (!pieces(e.points).some((p) => passes(p, near))) bad("labelOffLine", `${e.index}`);
  });

  // lines
  flow.edges.forEach((data, index) => {
    const e = edges.get(index);
    if (!e || e.points.length < 2) return bad("missing", `edge ${index}`);
    says(data.label, e.label?.lines ?? [], `label of edge ${index}`);
    const last = e.points.length - 1;
    const [from, to] = [nodes.get(data.from), nodes.get(data.to)];
    if (from && !onBorder(e.points[0], e.points[1], from)) bad("looseEnd", `edge ${index} at its start ${data.from}`);
    if (to && !onBorder(e.points[last], e.points[last - 1], to)) bad("looseEnd", `edge ${index} at its end ${data.to}`);
    const own = pieces(e.points);
    for (const [p, b] of [[e.points[0], from], [e.points[last], to]] as const) {
      if (b && (p.y === b.y || p.y === b.y + b.h) && Math.min(p.x - b.x, b.x + b.w - p.x) < CORNER - 1) bad("nearCorner", `edge ${index} at ${b.id}`);
    }
    if (own.some(([p, q]) => p.x !== q.x && p.y !== q.y)) bad("slanted", `edge ${index}`);
    for (const n of l.nodes) if (own.some((p) => passes(p, n))) bad("lineThroughNode", `edge ${index} through ${n.id}`);
    report.bends += e.points.length - 2;
    report.smallSteps += own.filter(([p, q], k) => k > 0 && k < own.length - 1 && data.from !== data.to && Math.abs(p.x - q.x) + Math.abs(p.y - q.y) < 10).length;
    report.titleHits += l.groups.filter((g) => own.some((p) => passes(p, g.title))).length;
  });
  l.edges.forEach((e, i) => l.edges.slice(i + 1).forEach((f) => {
    const seen: Point[] = [];
    let run = 0;
    for (const p of pieces(e.points)) for (const q of pieces(f.points)) {
      const m = meet(p, q);
      if (!m) continue;
      if ("run" in m) run = Math.max(run, m.run);
      else if (!seen.some((s) => Math.hypot(s.x - m.at.x, s.y - m.at.y) < 1)) seen.push(m.at);
    }
    report.crossings += seen.length;
    if (run > 1) bad("sharedRun", `edges ${e.index} and ${f.index} for ${run} px`);
  }));
  return report;
}
