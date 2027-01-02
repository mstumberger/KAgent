// Where the boxes stand (flow-canvas.md section 10): the places the daemon keeps laid over those of our own layout. Pure.
export interface At { x: number; y: number }
export type Places = Record<string, At>;

interface Placed { id: string; position: At }

/** A node with a kept place stands there, every other one where the layout put it. */
export function place<N extends Placed>(nodes: N[], kept: Places): N[] {
  return nodes.map((n) => (Object.hasOwn(kept, n.id) ? { ...n, position: kept[n.id] } : n));
}

/** Tidy: every node where the layout puts it, written down. */
export const tidied = (nodes: Placed[]): Places => Object.fromEntries(nodes.map((n) => [n.id, round(n.position)]));

const round = (at: At): At => ({ x: Math.round(at.x), y: Math.round(at.y) });

/** What of `moved` differs from where the nodes stand now, rounded. */
export function movedFrom(nodes: Placed[], moved: Places): Places {
  const out: Places = {};
  for (const n of nodes) {
    const to = moved[n.id];
    if (to && (Math.round(to.x) !== Math.round(n.position.x) || Math.round(to.y) !== Math.round(n.position.y))) out[n.id] = round(to);
  }
  return out;
}
