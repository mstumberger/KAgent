// The order inside each layer, with few crossings: every item goes to the mean place of its neighbours, sweep by sweep, and neighbours
// change places where that helps. A group is one block, and the groups keep one order from left to right in all layers.
import { mean, type Item, type Layers } from "./model";

const SWEEPS = 12;
/** An order of the groups gets this many sweeps at first; the best ones get them all. */
const FIRST_SWEEPS = 4;
const SECOND_LOOK = 3;
/** How many pairs of lines may be compared: a fixed amount of work, so the time has a bound and the answer never depends on the clock. */
const BUDGET = 1_500_000;
/** Up to this many groups every order is tried, with more only changes of two neighbours. */
const ALL_ORDERS = 4;

const renumber = (row: Item[]) => row.forEach((item, k) => { item.pos = k; });

/** Crossings between the lines of two items when `a` stands left of `b`. */
function crossed(a: Item[], b: Item[]): number {
  let n = 0;
  for (const p of a) for (const q of b) if (p.pos > q.pos) n++;
  return n;
}
function crossings(rows: Item[][]): number {
  let n = 0;
  for (const row of rows) for (let i = 0; i < row.length; i++) for (let j = i + 1; j < row.length; j++) n += crossed(row[i].down, row[j].down);
  return n;
}
/** What standing in this order costs more than the other way round. */
function gain(a: Item[], b: Item[]): number {
  let n = 0;
  for (const p of a) for (const q of b) n += crossed(p.up, q.up) + crossed(p.down, q.down) - crossed(q.up, p.up) - crossed(q.down, p.down);
  return n;
}

/** The blocks of a layer: the items of a group together, every other item alone. */
function blocks(row: Item[]): Item[][] {
  const found = new Map<string | Item, Item[]>();
  for (const item of row) {
    const key = item.group ?? item;
    const block = found.get(key);
    if (block) block.push(item);
    else found.set(key, [item]);
  }
  return [...found.values()];
}

function sweepRow(row: Item[], next: Item[], side: "up" | "down", groups: string[]) {
  const key = (item: Item) => (item[side].length ? mean(item[side].map((p) => p.pos)) : item.pos);
  const placed = blocks(row).map((items) => {
    const group = items[0].group;
    const tied = items.filter((i) => i[side].length);
    const beside = group ? next.filter((i) => i.group === group) : [];
    const at = tied.length ? mean(tied.map(key)) : beside.length ? mean(beside.map((i) => i.pos)) : items[0].pos;
    const sorted = items.map((item) => ({ item, at: key(item) })).sort((a, b) => a.at - b.at).map((e) => e.item);
    return { group, items: sorted, at };
  }).sort((a, b) => a.at - b.at);
  // the groups stand in the places the sort gave to groups, but in their fixed order
  const inOrder = placed.filter((b) => b.group).sort((a, b) => groups.indexOf(a.group!) - groups.indexOf(b.group!));
  row.splice(0, row.length, ...placed.flatMap((b) => (b.group ? inOrder.shift()! : b).items));
  renumber(row);
}

/** Neighbours change places while that removes crossings: items inside a block, and blocks that are not both groups. */
function swapNeighbours(rows: Item[][]) {
  for (let again = true, round = 0; again && round < 6; round++) {
    again = false;
    for (const row of rows) {
      for (let i = 1; i < row.length; i++) {
        const [a, b] = [row[i - 1], row[i]];
        if (a.group !== b.group || gain([a], [b]) <= 0) continue;
        row[i - 1] = b;
        row[i] = a;
        renumber(row);
        again = true;
      }
      const list = blocks(row);
      if (!list.some((b) => b[0].group)) continue;
      for (let i = 1; i < list.length; i++) {
        const [a, b] = [list[i - 1], list[i]];
        if (!a[0].group === !b[0].group || gain(a, b) <= 0) continue;
        list[i - 1] = b;
        list[i] = a;
        row.splice(0, row.length, ...list.flat());
        renumber(row);
        again = true;
      }
    }
  }
}

function* permutations(names: string[]): Generator<string[]> {
  if (names.length < 2) yield names;
  for (let i = 0; names.length > 1 && i < names.length; i++) {
    for (const rest of permutations([...names.slice(0, i), ...names.slice(i + 1)])) yield [names[i], ...rest];
  }
}

export function orderLayers({ rows, spans }: Layers) {
  const start = rows.map((row) => [...row]);
  let best = Infinity;
  let bestRows = start;
  // one sweep looks at every pair of lines between two layers a few times
  const perSweep = 4 * rows.reduce((sum, row) => sum + row.reduce((n, i) => n + i.down.length, row.length) ** 2, 0);
  let sweepsLeft = Math.max(2 * SWEEPS, Math.floor(BUDGET / perSweep));

  /** The fewest crossings found with the groups in this order. */
  const attempt = (groups: string[], sweeps: number): number => {
    let here = Infinity;
    rows.forEach((row, k) => { row.splice(0, row.length, ...start[k]); renumber(row); });
    for (let sweep = 0; sweep < sweeps && sweepsLeft > 0 && best > 0; sweep++, sweepsLeft--) {
      const down = sweep % 2 === 0;
      for (let k = 0; k < rows.length; k++) {
        const at = down ? k : rows.length - 1 - k;
        sweepRow(rows[at], rows[at + (down ? -1 : 1)] ?? [], down ? "up" : "down", groups);
      }
      swapNeighbours(rows);
      const now = crossings(rows);
      here = Math.min(here, now);
      if (now < best) {
        best = now;
        bestRows = rows.map((row) => [...row]);
      }
    }
    return here;
  };

  let groups = [...spans.keys()];
  if (groups.length < 2) attempt(groups, SWEEPS);
  else if (groups.length <= ALL_ORDERS) {
    const tried = [...permutations(groups)].map((names) => ({ names, fewest: attempt(names, FIRST_SWEEPS) }));
    tried.sort((a, b) => a.fewest - b.fewest);
    for (const { names } of tried.slice(0, SECOND_LOOK)) attempt(names, SWEEPS);
  } else {
    let fewest = attempt(groups, SWEEPS);
    for (let again = true; again && sweepsLeft > SWEEPS && best > 0;) {
      again = false;
      for (let i = 1; i < groups.length; i++) {
        const other = [...groups];
        [other[i - 1], other[i]] = [other[i], other[i - 1]];
        const now = attempt(other, FIRST_SWEEPS);
        if (now >= fewest) continue;
        fewest = now;
        groups = other;
        again = true;
      }
    }
    attempt(groups, SWEEPS);
  }
  rows.forEach((row, k) => { row.splice(0, row.length, ...bestRows[k]); renumber(row); });
}
