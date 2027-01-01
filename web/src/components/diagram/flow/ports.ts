// Where the lines meet the nodes.
import type { Chain, Item } from "./model";
import { CORNER, INSET } from "./sizes";

/** The piece of a line between two neighbouring layers: it leaves the upper one at `x1` and reaches the lower one at `x2`. */
export interface Link { upper: Item; lower: Item; x1: number; x2: number }
/** `of`: the pieces of each chain from top to bottom; `out` and `in`: the ones at the bottom and at the top of each node, left to right. */
export interface Links { all: Link[]; of: Map<Chain, Link[]>; out: [Item, Link[]][]; in: [Item, Link[]][] }

/** The usual room between two lines at a node. */
const STEP = 16;
/** A step this short in a line looks like a mistake: the end at a node gives way. */
const SNAP = 3;
/** So does this one, but only where the line keeps `CLEAR` from its neighbours at the node. */
const SNAP_FREE = 9;
const CLEAR = 8;

export function makeLinks(chains: Chain[]): Links {
  const all: Link[] = [];
  const of: Links["of"] = new Map();
  const out = new Map<Item, Link[]>();
  const into = new Map<Item, Link[]>();
  const add = (map: Map<Item, Link[]>, item: Item, link: Link) => {
    const list = map.get(item);
    if (list) list.push(link);
    else map.set(item, [link]);
  };
  for (const chain of chains) {
    const mine = chain.items.slice(1).map((lower, k) => {
      const link = { upper: chain.items[k], lower, x1: 0, x2: 0 };
      if (link.upper.kind === "node") add(out, link.upper, link);
      if (lower.kind === "node") add(into, lower, link);
      return link;
    });
    of.set(chain, mine);
    all.push(...mine);
  }
  for (const list of out.values()) list.sort((a, b) => a.lower.pos - b.lower.pos);
  for (const list of into.values()) list.sort((a, b) => a.upper.pos - b.upper.pos);
  return { all, of, out: [...out], in: [...into] };
}

/** Lines at one side of a node: spread evenly, but straight across from the other end where that is possible. */
function spread(item: Item, list: Link[], mine: "x1" | "x2", other: "x1" | "x2") {
  const n = list.length;
  const half = item.vertex!.size.w / 2 - INSET;
  const step = n > 1 ? Math.min(STEP, (2 * half) / (n - 1)) : 0;
  const [lo, hi] = [item.x - half, item.x + half];
  const want = list.map((link, k) => {
    const across = link[other];
    const at = across > lo - 1 && across < hi + 1 ? across : item.x + (k - (n - 1) / 2) * step;
    return Math.min(hi - (n - 1 - k) * step, Math.max(lo + k * step, at));
  });
  const right = [...want];
  const left = [...want];
  for (let k = 1; k < n; k++) right[k] = Math.max(right[k], right[k - 1] + step);
  for (let k = n - 2; k >= 0; k--) left[k] = Math.min(left[k], left[k + 1] - step);
  list.forEach((link, k) => { link[mine] = (right[k] + left[k]) / 2; });
}

/** Sets `x1` and `x2` of every link, from the `x` of the items. */
export function setPorts({ all, out, in: into }: Links) {
  for (const link of all) {
    link.x1 = link.upper.x;
    link.x2 = link.lower.x;
  }
  for (let round = 0; round < 3; round++) { // both ends in turns, so that a line gets straight when either end can give way
    for (const [item, list] of out) spread(item, list, "x1", "x2");
    for (const [item, list] of into) spread(item, list, "x2", "x1");
  }
  for (const [item, list] of out) straighten(item, list, "x1", "x2");
  for (const [item, list] of into) straighten(item, list, "x2", "x1");
}

function straighten(item: Item, list: Link[], mine: "x1" | "x2", other: "x1" | "x2") {
  const half = item.vertex!.size.w / 2 - CORNER;
  list.forEach((link, k) => {
    const to = link[other];
    const step = Math.abs(link[mine] - to);
    const clear = [list[k - 1], list[k + 1]].every((l) => !l || Math.abs(l[mine] - to) >= CLEAR);
    if (Math.abs(to - item.x) <= half && (step <= SNAP || (step <= SNAP_FREE && clear))) link[mine] = to;
  });
}
