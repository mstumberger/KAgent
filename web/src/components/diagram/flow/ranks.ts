// Which node stands above which: cycles are opened by turning arrows round, then every node gets a rank (0 at the top).
import type { Arrow, Vertex } from "./model";

/** Isolated nodes of a group stand in rows of at most this many. */
const ROW = 4;

function turn(a: Arrow) {
  [a.upper, a.lower] = [a.lower, a.upper];
  a.turned = !a.turned;
}

function connect(all: Vertex[], arrows: Arrow[]) {
  for (const v of all) {
    v.out = arrows.filter((a) => a.upper === v);
    v.in = arrows.filter((a) => a.lower === v);
  }
}

/** Is there a way down from `from` to `to`, not using arrows of kind `back` that are still undecided? */
function leads(from: Vertex, to: Vertex, arrows: Arrow[]): boolean {
  const seen = new Set([from]);
  for (const v of seen) { // a Set also walks what is added on the way
    if (v === to) return true;
    for (const a of arrows) if (a.upper === v && !a.back) seen.add(a.lower);
  }
  return false;
}

/** Turns arrows until none closes a cycle. The ones of kind `back` are the first choice, but only where they do go back. */
export function openCycles(all: Vertex[], arrows: Arrow[]) {
  connect(all, arrows);
  const state = new Map<Vertex, "open" | "done">();
  const closing: Arrow[] = [];
  const walk = (v: Vertex) => { // at most 40 deep: one level per node
    state.set(v, "open");
    for (const a of v.out) {
      if (a.back) continue;
      if (state.get(a.lower) === "open") closing.push(a);
      else if (!state.has(a.lower)) walk(a.lower);
    }
    state.set(v, "done");
  };
  for (const v of [...all.filter((n) => !n.in.length), ...all]) if (!state.has(v)) walk(v);
  closing.forEach(turn);
  for (const a of arrows) {
    if (!a.back) continue;
    if (leads(a.lower, a.upper, arrows)) turn(a);
    a.back = false;
  }
  connect(all, arrows);
}

const lowest = (v: Vertex) => (v.in.length ? Math.max(...v.in.map((a) => a.upper.rank)) + 1 : 0);
const highest = (v: Vertex) => Math.min(...v.out.map((a) => a.lower.rank)) - 1;

/** The longest way from the top, then every node moves inside its free range to where its arrows are shortest. */
export function setRanks(all: Vertex[]) {
  const known = new Set<Vertex>();
  const rank = (v: Vertex): number => {
    if (!known.has(v)) {
      v.rank = v.in.length ? 1 + Math.max(...v.in.map((a) => rank(a.upper))) : 0;
      known.add(v);
    }
    return v.rank;
  };
  all.forEach(rank);
  for (let pass = 0; pass < 8; pass++) {
    for (const v of pass % 2 ? all : [...all].reverse()) {
      if (v.out.length > v.in.length) v.rank = Math.max(v.rank, highest(v));
      else if (v.in.length > v.out.length) v.rank = Math.min(v.rank, lowest(v));
    }
  }
  flattenGroups(all);
  const used = [...new Set(all.map((v) => v.rank))].sort((a, b) => a - b);
  for (const v of all) v.rank = used.indexOf(v.rank);
}

/** A node with no arrow to a mate goes to the last or first rank of its group: a flat group is easier to read and leaves room beside it. */
function flattenGroups(all: Vertex[]) {
  const loose = (v: Vertex) => !v.in.length && !v.out.length;
  for (const group of new Set(all.map((v) => v.group))) {
    if (!group) continue;
    const mates = all.filter((v) => v.group === group);
    const tied = mates.filter((v) => !loose(v));
    for (const v of tied) {
      if ([...v.in, ...v.out].some((a) => a.upper.group === a.lower.group)) continue; // its rank among its mates means something
      const ranks = tied.map((m) => m.rank);
      if (!v.out.length) v.rank = Math.max(...ranks);
      else if (!v.in.length) v.rank = Math.min(highest(v), Math.max(v.rank, Math.min(...ranks)));
    }
    // nodes without any arrow fill the emptiest ranks of the group, then new ones below
    const first = tied.length ? Math.min(...tied.map((m) => m.rank)) : 0;
    const last = tied.length ? Math.max(...tied.map((m) => m.rank)) : 0;
    const filled = Array.from({ length: last - first + 1 }, (_, k) => tied.filter((m) => m.rank === first + k).length);
    for (const v of mates.filter(loose)) {
      if (Math.min(...filled) >= ROW) filled.push(0);
      const k = filled.indexOf(Math.min(...filled));
      filled[k]++;
      v.rank = first + k;
    }
  }
}
