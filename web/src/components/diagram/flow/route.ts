// Heights, and the lines as points. Between two layers lies a channel with the horizontal pieces; a frame's border and its name get room
// of their own there, so nothing else comes near them.
import { GAP, type Frames, type Item, type Layers } from "./model";
import type { Link, Links } from "./ports";
import type { TextSize } from "./sizes";
import { bendLines } from "./tracks";
import type { Box, EdgeLine, FlowLayout, GroupBox, LabelBox, NodeBox, Point } from "./types";

const TRACK = 11;
/** Room between a layer and the nearest track; less beside a label, which has no arrow head. */
const AIR = { node: 15, label: 9, underTracks: 15, overLabel: 5 };
/** Round a group's name, above and below. */
const TITLE_ROOM = 5;
/** How far a loop stands out of its node, and half its height. */
export const LOOP = { width: 18, half: 9, labelGap: 4 };

/** What a layer has to leave room for: the label of a loop can be higher than its node. */
const heightOf = (i: Item) => Math.max(i.h, i.vertex?.loop?.label?.h ?? 0);

/** What `route` needs to know of the layers' heights. */
interface Heights { top: number[]; bottom: number[]; channel: number[]; head: number[] }

const titleHeights = (layers: Layers, titles: Map<string, TextSize>) =>
  layers.rows.map((_, k) => Math.max(0, ...[...layers.spans].filter(([, s]) => s.first === k).map(([g]) => titles.get(g)!.h + 2 * TITLE_ROOM)));

function stack(layers: Layers, tracks: number[], titles: Map<string, TextSize>): Heights {
  const { rows, spans } = layers;
  const head = titleHeights(layers, titles);
  const ends = new Set([...spans.values()].map((s) => s.last));
  const labels = (k: number) => rows[k]?.some((i) => i.label) ?? false;
  const heights: Heights = { top: [], bottom: [], channel: [], head };
  let y = head[0];
  rows.forEach((row, k) => {
    const bottom = y + Math.max(0, ...row.map(heightOf));
    const channel = bottom + (ends.has(k) ? GAP.pad : 0) + (labels(k) || labels(k + 1) ? AIR.label : AIR.node);
    heights.top.push(y);
    heights.bottom.push(bottom);
    heights.channel.push(channel);
    y = channel + tracks[k] * TRACK + (labels(k + 1) ? AIR.overLabel : AIR.underTracks) + (head[k + 1] ?? 0);
  });
  return heights;
}

/** Does the line pass through the box, or closer than 3 px? (All pieces are horizontal or vertical.) */
const touches = (points: Point[], b: Box) => points.some((p, k) => {
  const q = points[k + 1];
  return q !== undefined && Math.max(p.x, q.x) > b.x - 3 && Math.min(p.x, q.x) < b.x + b.w + 3 && Math.max(p.y, q.y) > b.y && Math.min(p.y, q.y) < b.y + b.h;
});

/** The first place along the top of the frame where no line goes through the name, or the one with the fewest lines. */
function placeTitle(frame: Box, size: TextSize, edges: EdgeLine[]): LabelBox {
  const first = frame.x + 8;
  const at = (x: number): LabelBox => ({ x, y: frame.y + TITLE_ROOM, w: size.w, h: size.h, lines: size.lines });
  let best = at(first);
  let least = Infinity;
  for (let x = first; x + size.w <= frame.x + frame.w - 8 && least > 0; x += 4) {
    const hits = edges.filter((e) => touches(e.points, at(x))).length;
    if (hits >= least) continue;
    least = hits;
    best = at(x);
  }
  return best;
}

function loopLine(item: Item, node: NodeBox): EdgeLine {
  const { index, label } = item.vertex!.loop!;
  const right = node.x + node.w;
  const middle = node.y + Math.floor(node.h / 2);
  const x = right + LOOP.width;
  const points = [{ x: right, y: middle - LOOP.half }, { x, y: middle - LOOP.half }, { x, y: middle + LOOP.half }, { x: right, y: middle + LOOP.half }];
  return { index, points, ...(label && { label: { ...label, x: x + LOOP.labelGap, y: middle - Math.floor(label.h / 2) } }) };
}

export function route(layers: Layers, links: Links, frames: Frames, titles: Map<string, TextSize>): FlowLayout {
  const inChannel: Link[][] = layers.rows.map(() => []);
  for (const link of links.all) {
    link.x1 = Math.round(link.x1);
    link.x2 = Math.round(link.x2);
    inChannel[link.upper.layer].push(link);
  }
  const bent = inChannel.map(bendLines);
  const { top, bottom, channel, head } = stack(layers, bent.map((b) => b.tracks), titles);
  const middle = (item: Item) => Math.floor((top[item.layer] + bottom[item.layer] - item.h) / 2);

  const nodes: NodeBox[] = [];
  const edges: EdgeLine[] = [];
  for (const item of layers.rows.flat()) {
    if (item.kind !== "node") continue;
    const { id, size, loop } = item.vertex!;
    const node = { id, x: Math.round(item.x - size.w / 2), y: middle(item), ...size };
    nodes.push(node);
    if (loop) edges.push(loopLine(item, node));
  }
  for (const [{ arrow, items }, pieces] of links.of) {
    const points: Point[] = [{ x: pieces[0].x1, y: middle(items[0]) + items[0].h }];
    for (const link of pieces) {
      const layer = link.upper.layer;
      for (const bend of bent[layer].bends[inChannel[layer].indexOf(link)]) {
        const y = channel[layer] + Math.round((bend.track - 0.5) * TRACK);
        points.push({ x: bend.x1, y }, { x: bend.x2, y });
      }
    }
    points.push({ x: pieces[pieces.length - 1].x2, y: middle(items[items.length - 1]) });
    const on = items.find((i) => i.label);
    const label = on?.label && { ...on.label, x: Math.round(on.x - on.label.w / 2), y: middle(on) };
    edges.push({ index: arrow.index, points: arrow.turned ? points.reverse() : points, ...(label && { label }) });
  }
  const groups: GroupBox[] = [...layers.spans].map(([id, { first, last }]) => {
    const { left, right } = frames.get(id)!;
    const x = Math.round(left);
    const y = top[first] - head[first];
    const frame = { x, y, w: Math.round(right) - x, h: bottom[last] + GAP.pad - y };
    return { id, ...frame, title: placeTitle(frame, titles.get(id)!, edges) };
  });
  return atOrigin({ width: 0, height: 0, nodes, edges, groups });
}

/** Every box and point of a layout. */
const everything = (l: FlowLayout): (Point & Partial<Box>)[] =>
  [...l.nodes, ...l.groups, ...l.groups.map((g) => g.title), ...l.edges.flatMap((e) => [...e.points, ...(e.label ? [e.label] : [])])];

export function move(l: FlowLayout, dx: number, dy: number): FlowLayout {
  for (const b of everything(l)) {
    b.x += dx;
    b.y += dy;
  }
  return l;
}

/** The picture moved so that it starts at 0, with its size. */
function atOrigin(l: FlowLayout): FlowLayout {
  const all = everything(l);
  move(l, -Math.min(...all.map((b) => b.x)), -Math.min(...all.map((b) => b.y)));
  return { ...l, width: Math.max(...all.map((b) => b.x + (b.w ?? 0))), height: Math.max(...all.map((b) => b.y + (b.h ?? 0))) };
}
