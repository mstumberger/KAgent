// The arrow keys go from node to node (diagrams.md section 9.5): to the nearest one in that direction, else to the next one in
// reading order, so that every node can be reached.
import type { NodeBox } from "./types";

const DIRECTION: Record<string, [number, number]> = { ArrowRight: [1, 0], ArrowLeft: [-1, 0], ArrowDown: [0, 1], ArrowUp: [0, -1] };

const reading = (nodes: NodeBox[]) => [...nodes].sort((a, b) => a.y - b.y || a.x - b.x);

/** The id of the node `key` goes to from `from`; `null` when the key is not one of these. */
export function goTo(nodes: NodeBox[], from: string, key: string): string | null {
  const order = reading(nodes);
  if (key === "Home") return order[0].id;
  if (key === "End") return order[order.length - 1].id;
  const dir = Object.hasOwn(DIRECTION, key) ? DIRECTION[key] : undefined;
  const at = nodes.find((n) => n.id === from);
  if (!dir || !at) return null;
  const [dx, dy] = dir;
  let best: string | null = null;
  let least = Infinity;
  for (const n of nodes) {
    const x = n.x + n.w / 2 - (at.x + at.w / 2);
    const y = n.y + n.h / 2 - (at.y + at.h / 2);
    const ahead = x * dx + y * dy;
    // Up and down mean another row, left and right the same one.
    const across = Math.abs(dx ? y : x);
    if (ahead <= 1 || (dx !== 0 && across > (at.h + n.h) / 2)) continue;
    const cost = ahead + 2 * across;
    if (cost < least) [best, least] = [n.id, cost];
  }
  if (best) return best;
  const i = order.findIndex((n) => n.id === from);
  return order[i + (dx + dy > 0 ? 1 : -1)]?.id ?? from;
}
