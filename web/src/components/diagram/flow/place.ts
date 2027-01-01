// x positions. Each round moves every variable towards the middle of its neighbours and then makes the picture legal again: the mean of
// "push to the right" and "push to the left" keeps every distance. Then the lines are straightened one by one inside the free room.
import { makeColumns, type Apart } from "./columns";
import { GAP, type Frames, type Item, type Layers } from "./model";
import { setPorts, type Links } from "./ports";

const ROUNDS = 80;
const FINE_ROUNDS = 40;
/** How strongly two ends are drawn to each other. */
const PULL = { line: 6, only: 5, other: 1, group: 0.4 };

interface Pull { a: number; b: number; weight: number; offset: () => number }

/** Sets `x` of every item and of every link's ends, and returns the frames of the groups. */
export function placeItems(layers: Layers, links: Links, titles: Map<string, number>): Frames {
  const { count, apart, of, borders } = makeColumns(layers, titles);
  const x = new Float64Array(count);
  const after: Apart[][] = Array.from({ length: count }, () => []);
  const before: Apart[][] = Array.from({ length: count }, () => []);
  for (const d of apart) {
    after[d.a].push(d);
    before[d.b].push(d);
  }
  const members = new Map<string, Item[]>([...layers.spans.keys()].map((g) => [g, []]));
  for (const item of of.keys()) if (item.group) members.get(item.group)!.push(item);

  // a line pulls at the place where it meets the node, which is known once the ports are set
  const pulls: Pull[] = [];
  for (const link of links.all) {
    const [a, b] = [of.get(link.upper)!, of.get(link.lower)!];
    if (a === b) continue;
    const lines = (link.upper.kind === "line" ? 1 : 0) + (link.lower.kind === "line" ? 1 : 0);
    const atNode = link.upper.kind === "line" ? link.lower.up : link.upper.down;
    // a bend is better at the end that has more lines
    const weight = lines === 2 ? PULL.line : lines === 1 && atNode.length === 1 ? PULL.only : PULL.other;
    pulls.push({ a, b, weight, offset: () => link.x1 - link.upper.x - (link.x2 - link.lower.x) });
  }
  const ofVar: { other: number; weight: number; sign: number; pull: Pull }[][] = Array.from({ length: count }, () => []);
  for (const pull of pulls) {
    ofVar[pull.a].push({ other: pull.b, weight: pull.weight, sign: -1, pull });
    ofVar[pull.b].push({ other: pull.a, weight: pull.weight, sign: 1, pull });
  }
  const groupOf = new Map<number, { left: number; right: number }>();
  for (const [group, list] of members) for (const item of list) if (item.kind === "node") groupOf.set(of.get(item)!, borders.get(group)!);

  const wish = (v: number, withPorts: boolean): number => {
    let sum = 0;
    let weights = 0;
    for (const { other, weight, sign, pull } of ofVar[v]) {
      sum += weight * (x[other] + (withPorts ? sign * pull.offset() : 0));
      weights += weight;
    }
    const frame = withPorts ? undefined : groupOf.get(v); // a group keeps together
    if (frame) {
      sum += (PULL.group * (x[frame.left] + x[frame.right])) / 2;
      weights += PULL.group;
    }
    return weights ? sum / weights : x[v];
  };
  const legal = (want: Float64Array) => {
    const hi = Float64Array.from(want);
    const lo = Float64Array.from(want);
    for (const { a, b, gap } of apart) hi[b] = Math.max(hi[b], hi[a] + gap);
    for (let k = apart.length - 1; k >= 0; k--) lo[apart[k].a] = Math.min(lo[apart[k].a], lo[apart[k].b] - apart[k].gap);
    for (let v = 0; v < count; v++) x[v] = (hi[v] + lo[v]) / 2;
  };
  const clamp = (v: number, to: number) => {
    let at = to;
    for (const { b, gap } of after[v]) at = Math.min(at, x[b] - gap);
    for (const { a, gap } of before[v]) at = Math.max(at, x[a] + gap);
    x[v] = at;
  };
  const around = (set: (v: number, to: number) => void) => {
    for (const [group, list] of members) {
      const { left, right } = borders.get(group)!;
      set(left, Math.min(...list.map((i) => x[of.get(i)!] - i.left)) - GAP.pad);
      set(right, Math.max(...list.map((i) => x[of.get(i)!] + i.right)) + GAP.pad);
    }
  };
  const cost = () => {
    let sum = 2 * (Math.max(...x) - Math.min(...x));
    for (const { a, b, weight } of pulls) sum += weight * Math.abs(x[a] - x[b]);
    for (const { left, right } of borders.values()) sum += x[right] - x[left];
    return sum;
  };

  // all together: finds the overall shape, but can push groups apart, so the best round counts
  let best = Infinity;
  let bestX = x.slice();
  const keep = () => {
    const now = cost();
    if (now >= best) return;
    best = now;
    bestX = x.slice();
  };
  legal(new Float64Array(count));
  for (let round = 0; round < ROUNDS; round++) {
    keep();
    const want = x.map((at, v) => (at + wish(v, false)) / 2);
    around((v, to) => { want[v] = to; });
    legal(want);
  }
  keep();
  x.set(bestX);

  // one by one inside the free room: never pushes anything, makes lines straight
  const settle = () => {
    for (const [item, v] of of) item.x = x[v];
    setPorts(links);
  };
  const straighten = (rounds: number, withPorts: boolean) => {
    for (let round = 0; round < rounds; round++) {
      for (let k = 0; k < count; k++) {
        const v = round % 2 ? k : count - 1 - k;
        if (ofVar[v].length) clamp(v, wish(v, withPorts));
      }
      around(clamp);
      if (withPorts) settle();
    }
  };
  straighten(FINE_ROUNDS, false);
  settle();
  straighten(6, true);

  const frames: Frames = new Map();
  for (const [group, list] of members) {
    const width = titles.get(group)! + 2 * GAP.pad;
    const border = borders.get(group)!;
    const left = Math.min(...list.map((i) => i.x - i.left)) - GAP.pad;
    // the two variables leave room for the name, also when they could not come close to the nodes
    const right = Math.max(...list.map((i) => i.x + i.right)) + GAP.pad;
    const wide = Math.max(right, Math.min(x[border.right], left + width));
    frames.set(group, { left: Math.min(left, wide - width), right: wide });
  }
  return frames;
}
