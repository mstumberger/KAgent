// The layout of a flow (diagrams.md section 9.2): a pure function from the checked data to positions, layered from top to bottom.
// Separate parts -> cycles opened -> ranks -> layers -> order -> x positions -> lines with right angles in tracks of their own.
import { makeLayers } from "./layers";
import { GAP, type Arrow, type Vertex } from "./model";
import { orderLayers } from "./order";
import { placeItems } from "./place";
import { makeLinks } from "./ports";
import { openCycles, setRanks } from "./ranks";
import { LOOP, move, route } from "./route";
import { labelSize, nodeSize, titleSize } from "./sizes";
import type { Flow, FlowLayout, FlowNode } from "./types";

/** Separate parts stand beside each other up to this width: at 75% it fits a column of 700 px (section 9.4). */
const SHELF = 930;

export function layoutFlow(flow: Flow): FlowLayout {
  const out: FlowLayout = { width: 0, height: 0, nodes: [], edges: [], groups: [] };
  let x = GAP.margin;
  let y = GAP.margin;
  let high = 0;
  for (const nodes of separateParts(flow)) {
    const part = layoutPart(nodes, flow);
    if (x > GAP.margin && x + part.width + GAP.margin > SHELF) {
      x = GAP.margin;
      y += high + GAP.part;
      high = 0;
    }
    move(part, x, y);
    out.nodes.push(...part.nodes);
    out.edges.push(...part.edges);
    out.groups.push(...part.groups);
    out.width = Math.max(out.width, x + part.width + GAP.margin);
    high = Math.max(high, part.height);
    out.height = Math.max(out.height, y + high + GAP.margin);
    x += part.width + GAP.part;
  }
  const place = new Map(flow.nodes.map((n, k) => [n.id, k]));
  out.nodes.sort((a, b) => place.get(a.id)! - place.get(b.id)!);
  out.edges.sort((a, b) => a.index - b.index);
  return out;
}

/** The nodes that hang together by an edge or a group, each part in the order of the data. */
function separateParts({ nodes, edges }: Flow): FlowNode[][] {
  const part = new Map(nodes.map((n, k) => [n.id, k]));
  const join = (a: string, b: string) => {
    const [to, from] = [part.get(a)!, part.get(b)!];
    if (to !== from) for (const [id, p] of part) if (p === from) part.set(id, to);
  };
  const firstOf = new Map<string, string>();
  for (const n of nodes) {
    if (!n.group) continue;
    if (firstOf.has(n.group)) join(firstOf.get(n.group)!, n.id);
    else firstOf.set(n.group, n.id);
  }
  for (const e of edges) join(e.from, e.to);
  const parts = new Map<number, FlowNode[]>();
  for (const n of nodes) {
    const list = parts.get(part.get(n.id)!);
    if (list) list.push(n);
    else parts.set(part.get(n.id)!, [n]);
  }
  return [...parts.values()];
}

/** One part, from 0. */
function layoutPart(nodes: FlowNode[], flow: Flow): FlowLayout {
  const vertices = new Map<string, Vertex>();
  for (const n of nodes) {
    vertices.set(n.id, { id: n.id, group: n.group ?? null, size: nodeSize(n, 0), left: 0, right: 0, rank: 0, out: [], in: [] });
  }
  const arrows: Arrow[] = [];
  flow.edges.forEach((e, index) => {
    const [upper, lower] = [vertices.get(e.from), vertices.get(e.to)];
    if (!upper || !lower) return; // another part
    const label = e.label ? labelSize(e.label) : undefined;
    if (upper === lower) upper.loop = { index, label };
    else arrows.push({ index, upper, lower, label, back: e.kind === "back", turned: false });
  });

  const all = [...vertices.values()];
  openCycles(all, arrows);
  for (const n of nodes) { // the sizes, now that it is known how many lines meet each side
    const v = vertices.get(n.id)!;
    v.size = nodeSize(n, Math.max(v.in.length, v.out.length));
    v.left = v.right = v.size.w / 2;
    if (v.loop) v.right += LOOP.width + (v.loop.label ? LOOP.labelGap + v.loop.label.w : 0);
  }
  setRanks(all);
  const layers = makeLayers(all, arrows);
  orderLayers(layers);
  const titles = new Map([...layers.spans.keys()].map((group) => [group, titleSize(group)]));
  const links = makeLinks(layers.chains);
  const frames = placeItems(layers, links, new Map([...titles].map(([group, size]) => [group, size.w])));
  return route(layers, links, frames, titles);
}
