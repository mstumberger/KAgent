// A squarified treemap (Bruls, Huizing, van Wijk): rectangles by value with aspect ratios near 1. Pure, no dependency.
export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}
export interface Placed<T> extends Rect {
  item: T;
}

function worst(row: number[], side: number): number {
  const sum = row.reduce((a, b) => a + b, 0);
  const max = Math.max(...row);
  const min = Math.min(...row);
  return Math.max((side * side * max) / (sum * sum), (sum * sum) / (side * side * min));
}

/** Items with a positive value, largest first, into `rect`. The rectangles tile it exactly. */
export function squarify<T>(items: { item: T; value: number }[], rect: Rect): Placed<T>[] {
  const live = items.filter((i) => i.value > 0).sort((a, b) => b.value - a.value);
  const total = live.reduce((a, i) => a + i.value, 0);
  if (live.length === 0 || total <= 0 || rect.w <= 0 || rect.h <= 0) return [];
  // Values as areas of the rectangle.
  const scale = (rect.w * rect.h) / total;
  const areas = live.map((i) => i.value * scale);
  const out: Placed<T>[] = [];
  let { x, y, w, h } = rect;
  let start = 0;
  while (start < live.length) {
    const side = Math.min(w, h);
    let end = start + 1;
    while (end < live.length && worst(areas.slice(start, end + 1), side) <= worst(areas.slice(start, end), side)) end++;
    const row = areas.slice(start, end);
    const sum = row.reduce((a, b) => a + b, 0);
    if (w >= h) {
      // A column on the left, as wide as the row's area needs.
      const cw = sum / h;
      let cy = y;
      row.forEach((a, k) => {
        const ch = a / cw;
        out.push({ x, y: cy, w: cw, h: ch, item: live[start + k].item });
        cy += ch;
      });
      x += cw;
      w -= cw;
    } else {
      const rh = sum / w;
      let cx = x;
      row.forEach((a, k) => {
        const cw = a / rh;
        out.push({ x: cx, y, w: cw, h: rh, item: live[start + k].item });
        cx += cw;
      });
      y += rh;
      h -= rh;
    }
    start = end;
  }
  return out;
}

/** A stable hue for a name (the top-level folder it is under). */
export function hue(name: string): number {
  let h = 0;
  for (const c of name) h = (h * 31 + c.charCodeAt(0)) % 360;
  return h;
}
