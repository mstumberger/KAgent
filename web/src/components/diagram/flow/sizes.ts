// How large a box has to be for its text (monospace cells at 12 px, `text.ts`). The drawing uses the same paddings.
import { LINE, fit, widthOf, wrap } from "../text";
import type { FlowNode } from "./types";

export const NODE = { padX: 14, padY: 9, minWidth: 84, cells: 20 };
export const LABEL = { padX: 5, padY: 2, cells: 16 };
export const TITLE = { padX: 6, padY: 2, cells: 24 };
/** No line meets a node closer than this to its corner, so a kind may cut the corners up to here. */
export const CORNER = 10;
/** Where the lines are spread: a little further in, so that one can still give way towards the corner. */
export const INSET = CORNER + 4;
/** The least room between two lines at one side of a node. */
export const PORT_MIN = 10;
const MAX_LINES = 3;

export interface TextSize { w: number; h: number; lines: string[] }
export interface NodeSize { w: number; h: number; lines: string[]; subLines: string[] }

const widest = (lines: string[]) => Math.ceil(Math.max(0, ...lines.map(widthOf)));
const wrapped = (text: string, cells: number) => wrap(text, fit(text, cells, MAX_LINES));

/** `ports`: how many lines meet the busier side of the node; every one needs a place of its own. */
export function nodeSize(node: FlowNode, ports: number): NodeSize {
  const lines = wrapped(node.label, NODE.cells);
  const subLines = node.sub ? wrapped(node.sub, NODE.cells) : [];
  return {
    w: Math.max(NODE.minWidth, widest([...lines, ...subLines]) + 2 * NODE.padX, 2 * INSET + PORT_MIN * (ports - 1)),
    h: (lines.length + subLines.length) * LINE + 2 * NODE.padY,
    lines,
    subLines,
  };
}

function textSize(text: string, style: typeof LABEL): TextSize {
  const lines = wrapped(text, style.cells);
  return { w: widest(lines) + 2 * style.padX, h: lines.length * LINE + 2 * style.padY, lines };
}
export const labelSize = (text: string) => textSize(text, LABEL);
export const titleSize = (name: string) => textSize(name, TITLE);
