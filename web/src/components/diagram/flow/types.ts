// The data of a flow (diagrams.md section 9.1) with its defaults filled in, and the result of its layout.
import type { Evidence, Source } from "../data";

export type NodeKind = "start" | "step" | "decision" | "service" | "store" | "external" | "wait" | "ok" | "fail";
export type EdgeKind = "normal" | "async" | "back" | "fail";

/** Set by the page for what it draws itself (section 10.1); the check of a stored diagram never sets it. */
export type NodeTone = "active" | "attention" | "off";

export interface FlowNode { id: string; label: string; sub?: string; kind: NodeKind; group?: string; tone?: NodeTone }
export interface FlowEdge { from: string; to: string; label?: string; kind: EdgeKind }
export type Flow = { title: string; evidence: Evidence; source?: Source[]; type: "flow"; nodes: FlowNode[]; edges: FlowEdge[] };

export interface Point { x: number; y: number }
/** `x` and `y` are the top left corner. */
export interface Box extends Point { w: number; h: number }

export interface NodeBox extends Box { id: string; lines: string[]; subLines: string[] }
export interface LabelBox extends Box { lines: string[] }
export interface EdgeLine {
  /** The edge's place in `Flow.edges`. */
  index: number;
  /** From the border of `from` to the border of `to`, in right angles. */
  points: Point[];
  label?: LabelBox;
}
/** `id` is the group's name; `title` is where the name stands along the top of the frame, clear of the lines when there is room. */
export interface GroupBox extends Box { id: string; title: LabelBox }
/** Nodes and edges stand in the order of the data, groups in the order of their first node. */
export interface FlowLayout { width: number; height: number; nodes: NodeBox[]; edges: EdgeLine[]; groups: GroupBox[] }
