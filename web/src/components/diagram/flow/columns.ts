// The unknowns of the x positions: one variable per column (a node, or a long line that stays straight over several layers) and two per
// group, its borders. "a stands left of b" is a least distance between two variables.
import { GAP, type Item, type Layers } from "./model";

/** `b` is at least `gap` right of `a`. */
export interface Apart { a: number; b: number; gap: number }
export interface Columns {
  /** The variables are numbered so that every distance goes from a lower number to a higher one. */
  count: number;
  /** Sorted by `a`. */
  apart: Apart[];
  of: Map<Item, number>;
  borders: Map<string, { left: number; right: number }>;
}

/**
 * Sorts variables so that every distance goes from an earlier one to a later one. `same` says which variables are one. The answer is null
 * when they go in a circle. It is asked several times per line, so it works on the same few arrays every time.
 */
function sorter(count: number, apart: Apart[]): (same: Int32Array) => number[] | null {
  const open = new Int32Array(count);
  const firstOf = new Int32Array(count); // the distances that start at a variable, as a linked list
  const nextOf = new Int32Array(apart.length);
  return (same) => {
    open.fill(0);
    firstOf.fill(-1);
    for (let k = 0; k < apart.length; k++) {
      const [a, b] = [same[apart[k].a], same[apart[k].b]];
      if (a === b) return null;
      open[b]++;
      nextOf[k] = firstOf[a];
      firstOf[a] = k;
    }
    const sorted: number[] = [];
    let all = 0;
    for (let v = 0; v < count; v++) {
      if (same[v] !== v) continue;
      all++;
      if (!open[v]) sorted.push(v);
    }
    for (let i = 0; i < sorted.length; i++) {
      for (let k = firstOf[sorted[i]]; k >= 0; k = nextOf[k]) {
        const b = same[apart[k].b];
        if (--open[b] === 0) sorted.push(b);
      }
    }
    return sorted.length === all ? sorted : null;
  };
}

function distances({ rows }: Layers, of: Map<Item, number>, borders: Columns["borders"], titles: Map<string, number>): Apart[] {
  const apart: Apart[] = [];
  const add = (a: number, b: number, gap: number) => apart.push({ a, b, gap });
  for (const [group, { left, right }] of borders) add(left, right, titles.get(group)! + 2 * GAP.pad);
  for (const row of rows) {
    row.forEach((b, k) => {
      const a = row.at(k ? k - 1 : row.length);
      const bFrame = b.group ? borders.get(b.group)! : null;
      if (a && a.group === b.group) {
        const lines = (a.kind === "line" ? 1 : 0) + (b.kind === "line" ? 1 : 0);
        add(of.get(a)!, of.get(b)!, a.right + b.left + [GAP.node, GAP.mixed, GAP.line][lines]);
      } else {
        const aFrame = a?.group ? borders.get(a.group)! : null;
        if (a) {
          const gap = aFrame && bFrame ? GAP.group : GAP.mixed + (aFrame ? b.left : a.right);
          add(aFrame ? aFrame.right : of.get(a)!, bFrame ? bFrame.left : of.get(b)!, gap);
        }
        if (bFrame && b.kind !== "hold") add(bFrame.left, of.get(b)!, b.left + GAP.pad);
      }
      if (bFrame && b.kind !== "hold" && row[k + 1]?.group !== b.group) add(of.get(b)!, bFrame.right, b.right + GAP.pad);
    });
  }
  return apart;
}

/** `titles`: the width of each group's name. */
export function makeColumns(layers: Layers, titles: Map<string, number>): Columns {
  const of = new Map<Item, number>();
  const borders: Columns["borders"] = new Map();
  let count = 0;
  for (const group of layers.spans.keys()) borders.set(group, { left: count++, right: count++ });
  for (const item of layers.rows.flat()) if (item.kind !== "hold") of.set(item, count++);

  // A long line becomes one variable, so it is straight, as far as no other straight line stands on both sides of it.
  const raw = distances(layers, of, borders, titles);
  const same = Int32Array.from({ length: count }, (_, v) => v);
  const sort = sorter(count, raw);
  const lines = layers.chains.map((c) => c.items.slice(1, -1)).filter((l) => l.length > 1);
  for (const line of lines.sort((a, b) => b.length - a.length)) {
    for (let from = 0; from < line.length;) {
      const join = (to: number) => { for (let k = from; k < line.length; k++) same[of.get(line[k])!] = of.get(line[k < to ? from : k])!; };
      // joining more never opens a circle again, so the longest stretch is found by halving
      let good = from + 1;
      let bad = line.length + 1;
      for (let to = line.length; bad - good > 1 || to === line.length; to = (good + bad) >> 1) {
        join(to);
        if (sort(same)) good = to;
        else bad = to;
        if (good === line.length) break;
      }
      join(good);
      from = good;
    }
  }

  // number the variables that are left, from left to right
  const number = new Int32Array(count);
  const sorted = sort(same)!; // the last stretch of every line was one that opens no circle
  sorted.forEach((v, k) => { number[v] = k; });
  const numberOf = (v: number) => number[same[v]];
  for (const b of borders.values()) {
    b.left = numberOf(b.left);
    b.right = numberOf(b.right);
  }
  for (const [item, v] of of) of.set(item, numberOf(v));
  const apart = raw.map(({ a, b, gap }) => ({ a: numberOf(a), b: numberOf(b), gap }));
  apart.sort((p, q) => p.a - q.a);
  return { count: sorted.length, apart, of, borders };
}
