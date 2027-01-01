// The layers of the picture: one per rank, and one between two ranks where a label has to stand. An arrow over several layers gets a
// place in each of them, so the later steps only ever deal with neighbouring layers.
import type { Arrow, Chain, Item, Layers, Span, Vertex } from "./model";
import type { TextSize } from "./sizes";

export function makeLayers(all: Vertex[], arrows: Arrow[]): Layers {
  // a label stands right after the node its arrow starts from
  const labelRank = (a: Arrow) => (a.turned ? a.lower.rank - 1 : a.upper.rank);
  const withLabel = new Set(arrows.filter((a) => a.label).map(labelRank));
  const layerOf: number[] = [];
  let count = 0;
  for (let rank = 0; rank <= Math.max(...all.map((v) => v.rank)); rank++) {
    layerOf.push(count);
    count += withLabel.has(rank) ? 2 : 1;
  }
  const rows: Item[][] = Array.from({ length: layerOf[layerOf.length - 1] + 1 }, () => []);
  const put = (layer: number, kind: Item["kind"], group: string | null, rest: Partial<Item> = {}): Item => {
    const item: Item = { kind, group, layer, pos: rows[layer].length, left: 0, right: 0, h: 0, up: [], down: [], x: 0, ...rest };
    rows[layer].push(item);
    return item;
  };

  // depth first from the top: a start order in which neighbours are already near each other
  const itemOf = new Map<Vertex, Item>();
  const visit = (v: Vertex) => { // at most 40 deep
    if (itemOf.has(v)) return;
    itemOf.set(v, put(layerOf[v.rank], "node", v.group, { vertex: v, left: v.left, right: v.right, h: v.size.h }));
    v.out.forEach((a) => visit(a.lower));
  };
  [...all].sort((a, b) => a.rank - b.rank).forEach(visit);

  const spans = new Map<string, Span>();
  for (const v of all) {
    if (!v.group) continue;
    const layer = layerOf[v.rank];
    const s = spans.get(v.group);
    spans.set(v.group, { first: Math.min(layer, s?.first ?? layer), last: Math.max(layer, s?.last ?? layer) });
  }

  const chains = arrows.map((arrow): Chain => {
    const first = itemOf.get(arrow.upper)!;
    const last = itemOf.get(arrow.lower)!;
    const group = first.group === last.group ? first.group : null;
    const items = [first];
    for (let layer = first.layer + 1; layer < last.layer; layer++) {
      const label: TextSize | undefined = layer === layerOf[labelRank(arrow)] + 1 ? arrow.label : undefined;
      const half = label ? label.w / 2 : 0;
      items.push(put(layer, "line", group, { label, left: half, right: half, h: label?.h ?? 0 }));
    }
    items.push(last);
    for (let k = 1; k < items.length; k++) {
      items[k - 1].down.push(items[k]);
      items[k].up.push(items[k - 1]);
    }
    return { arrow, items };
  });

  for (const [group, { first, last }] of spans) {
    for (let layer = first; layer <= last; layer++) if (!rows[layer].some((i) => i.group === group)) put(layer, "hold", group);
  }
  return { rows, chains, spans };
}
