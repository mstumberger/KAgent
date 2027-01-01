// What the steps of the layout hand to each other. One part of the picture (nodes that hang together) is laid out at a time.
import type { NodeSize, TextSize } from "./sizes";

export const GAP = {
  /** Between two nodes, a node and a line, two lines in one layer. */
  node: 30, mixed: 16, line: 14,
  /** Inside a group's frame, and between two frames. */
  pad: 14, group: 22,
  /** Between two parts, and round the picture. */
  part: 48, margin: 12,
};

export interface Vertex {
  id: string;
  group: string | null;
  size: NodeSize;
  /** What the node needs left and right of its middle; a loop stands on its right. */
  left: number;
  right: number;
  rank: number;
  out: Arrow[];
  in: Arrow[];
  loop?: { index: number; label?: TextSize };
}

/** An edge as the layout sees it: `upper` stands above `lower`. `turned`: the drawn arrow goes up, from `lower` to `upper`. */
export interface Arrow { index: number; upper: Vertex; lower: Vertex; label?: TextSize; back: boolean; turned: boolean }

/** One place in a layer: a node, a line passing through (with its label in one layer), or a place held for a group that has nothing here. */
export interface Item {
  kind: "node" | "line" | "hold";
  vertex?: Vertex;
  label?: TextSize;
  group: string | null;
  layer: number;
  /** The place in the layer, from the left. */
  pos: number;
  left: number;
  right: number;
  h: number;
  up: Item[];
  down: Item[];
  /** The middle. */
  x: number;
}

/** The items of an arrow from its upper node to its lower one, one per layer. */
export interface Chain { arrow: Arrow; items: Item[] }
/** The first and the last layer of a group. */
export interface Span { first: number; last: number }
export interface Layers { rows: Item[][]; chains: Chain[]; spans: Map<string, Span> }
/** Left and right border of each group. */
export type Frames = Map<string, { left: number; right: number }>;

export const mean = (values: number[]) => values.reduce((sum, v) => sum + v, 0) / values.length;
