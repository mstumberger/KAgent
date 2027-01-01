// `flowchart` and `graph` (docs/specs/diagrams.md section 12.3), read by a scanner that moves forward only. Every line is understood
// or the whole source is `null`.
import type { EdgeKind, NodeKind } from "../flow/types";
import { decode } from "./text";

const MAX_NODES = 40;
const MAX_EDGES = 60;
const DIRECTION = /^(TB|TD|BT|LR|RL)$/;
/** What ends a node's id (a `-`, `=` or `.` only where a link starts). */
const ID_END = /[\s()[\]{}<>|"&;:=@~`,]/;
const LOOK = /^(classDef|class|style|linkStyle)[ \t]+[\p{L}\p{N}_]/u;

/** Opening, closing, kind; a longer opening stands before a shorter one that starts it. */
const SHAPES: readonly [string, string, NodeKind][] = [
  ["((", "))", "start"], ["([", "])", "start"], ["[[", "]]", "step"], ["[(", ")]", "store"], ["[/", "/]", "step"],
  ["{{", "}}", "step"], ["[", "]", "step"], ["(", ")", "step"], ["{", "}", "decision"], [">", "]", "step"],
];

/** A link without text inside it: its line, and an end of `>`, `x` or `o`. */
const LINK = /(?:-{2,}[>xo]|-{3,}|-\.+-[>xo]?|={2,}[>xo]|={3,})/y;
/** The start of a link with text inside it, and the end that closes it. */
const TEXT_LINKS: readonly [RegExp, RegExp, boolean][] = [
  [/--(?![->xo])/y, /-{2,}[>xo]|-{3,}/g, false],
  [/-\.(?![-.>xo])/y, /(?<!\.)\.+-[>xo]?/g, true],
  [/==(?![=>xo])/y, /={2,}[>xo]|={3,}/g, false],
];

export interface MermaidNode { id: string; label: string; kind: NodeKind; group?: string }
export interface MermaidEdge { from: string; to: string; label?: string; kind: EdgeKind }

/** Thrown for what is not understood. */
class No extends Error {}
const no = (): never => { throw new No(); };

interface State {
  nodes: Map<string, MermaidNode>;
  edges: MermaidEdge[];
  /** The id and the name of every subgraph. */
  groups: Map<string, string>;
  /** The subgraph being read. */
  group?: string;
  members: number;
}

class Cursor {
  at = 0;
  readonly s: string;
  constructor(s: string) {
    this.s = s;
  }
  space() {
    while (this.s[this.at] === " " || this.s[this.at] === "\t") this.at++;
  }
  eat(token: string) {
    if (!this.s.startsWith(token, this.at)) return false;
    this.at += token.length;
    return true;
  }
  match(re: RegExp): string | null {
    re.lastIndex = this.at;
    const m = re.exec(this.s);
    if (!m) return null;
    this.at += m[0].length;
    return m[0];
  }
  /** Up to `end`, which is passed too. */
  until(end: string): string {
    const found = this.s.indexOf(end, this.at);
    if (found < 0) no();
    const out = this.s.slice(this.at, found);
    this.at = found + end.length;
    return out;
  }
  get done() {
    return this.at >= this.s.length;
  }
}

/** A label as it is drawn: no icon, image or markdown string. */
function label(raw: string): string {
  if (/fa[a-z]?:fa-|<img/i.test(raw) || raw.trim().startsWith("`")) no();
  return decode(raw) || no();
}

function nodeId(c: Cursor): string {
  const start = c.at;
  for (; c.at < c.s.length; c.at++) {
    const ch = c.s[c.at];
    const next = c.s[c.at + 1];
    if (ID_END.test(ch)) break;
    if (ch === "-" && (next === "-" || next === "." || next === ">")) break;
  }
  const id = c.s.slice(start, c.at);
  if (!id || id === "end" || id === "subgraph" || id === "click") no();
  return id;
}

/** The text inside a shape and the closing of it. */
function inside(c: Cursor, open: string, close: string): string {
  c.space();
  if (c.eat('"')) {
    const text = c.until('"');
    c.space();
    if (!c.eat(close)) no();
    return text;
  }
  const start = c.at;
  let depth = 0;
  for (; c.at < c.s.length; c.at++) {
    if (depth === 0 && c.s.startsWith(close, c.at)) {
      const text = c.s.slice(start, c.at);
      c.at += close.length;
      // `(-text-)` is an ellipse, which is not one of ours; a quote in the middle is not Mermaid.
      if (text.includes('"') || (open === "(" && /^-.*-$/.test(text))) no();
      return text;
    }
    // Brackets inside a text: a round one has to be closed before the shape is, one of the shape's own kind is not read.
    if (c.s[c.at] === "(") depth++;
    else if (c.s[c.at] === ")") depth--;
    else if (c.s[c.at] === open[open.length - 1] && open !== ">") no();
    if (depth < 0) no();
  }
  return no();
}

/** One node of a statement: its id, and perhaps a shape with a text and a class. */
function node(c: Cursor, state: State): string {
  c.space();
  const id = nodeId(c);
  if (c.s.startsWith("(((", c.at) || c.s.startsWith("[\\", c.at)) no();
  const shape = SHAPES.find(([open]) => c.eat(open));
  let known = state.nodes.get(id);
  if (!known) {
    if (state.nodes.size >= MAX_NODES) no();
    known = { id, label: id, kind: "step" };
    state.nodes.set(id, known);
  }
  if (shape) {
    known.label = label(inside(c, shape[0], shape[1]));
    known.kind = shape[2];
  }
  if (c.eat(":::") && !c.match(/[\p{L}\p{N}_-]+/uy)) no();
  if (state.group !== undefined) {
    if (known.group !== undefined && known.group !== state.group) no();
    known.group = state.group;
    state.members++;
  }
  return id;
}

function nodeGroup(c: Cursor, state: State): string[] {
  const ids = [node(c, state)];
  for (c.space(); c.eat("&"); c.space()) {
    if (ids.length >= MAX_NODES) no();
    ids.push(node(c, state));
  }
  return ids;
}

/** The kind of a link from its line and end; one without a direction has none. */
function kindOf(link: string, dotted: boolean): EdgeKind {
  const end = link[link.length - 1];
  if (end !== ">" && end !== "x" && end !== "o") no();
  return end === "x" ? "fail" : dotted ? "async" : "normal";
}

function edge(c: Cursor): { kind: EdgeKind; label?: string } {
  for (const [open, close, dotted] of TEXT_LINKS) {
    if (!c.match(open)) continue;
    close.lastIndex = c.at;
    const end = close.exec(c.s) ?? no();
    const text = c.s.slice(c.at, end.index);
    c.at = end.index + end[0].length;
    c.space();
    if (c.s[c.at] === "|") no();
    return { kind: kindOf(end[0], dotted), label: label(text.trim().replace(/^"(.*)"$/, "$1")) };
  }
  const link = c.match(LINK) ?? no();
  const kind = kindOf(link, link.includes("."));
  c.space();
  if (!c.eat("|")) return { kind };
  c.space();
  let text: string;
  if (c.eat('"')) {
    text = c.until('"');
    c.space();
    if (!c.eat("|")) no();
  } else text = c.until("|");
  return { kind, label: label(text) };
}

/** `a & b --> c -->|text| d` up to a `;` or the end of the line. */
function chain(c: Cursor, state: State) {
  let from = nodeGroup(c, state);
  for (c.space(); !c.done && c.s[c.at] !== ";"; c.space()) {
    const link = edge(c);
    const to = nodeGroup(c, state);
    if (state.edges.length + from.length * to.length > MAX_EDGES) no();
    for (const a of from) for (const b of to) state.edges.push({ from: a, to: b, ...link });
    from = to;
  }
}

function subgraph(rest: string, state: State) {
  if (state.group !== undefined) no();
  const text = rest.trim().replace(/;$/, "").trim();
  const titled = /^([^\s[\]"]+)[ \t]*\[(.*)\]$/.exec(text);
  const name = label(titled ? titled[2].trim().replace(/^"(.*)"$/, "$1") : text.replace(/^"(.*)"$/, "$1"));
  if (!titled && /[[\]";]/.test(name)) no();
  const id = titled ? titled[1] : name;
  if (state.groups.has(id) || [...state.groups.values()].includes(name)) no();
  state.groups.set(id, name);
  state.group = name;
  state.members = 0;
}

/** The statements of one line. */
function line(text: string, state: State) {
  const c = new Cursor(text);
  for (;;) {
    c.space();
    while (c.eat(";")) c.space();
    if (c.done) return;
    const rest = c.s.slice(c.at);
    if (/^subgraph(\s|$)/.test(rest)) return subgraph(rest.slice(8), state);
    if (/^end[ \t]*(;|$)/.test(rest)) {
      if (state.group === undefined || state.members === 0) no();
      state.group = undefined;
      c.at += 3;
    } else if (LOOK.test(rest) || /^direction[ \t]+(TB|TD|BT|LR|RL)[ \t]*(;|$)/.test(rest)) {
      const semi = c.s.indexOf(";", c.at);
      c.at = semi < 0 ? c.s.length : semi;
    } else chain(c, state);
    c.space();
    if (!c.done && !c.eat(";")) no();
  }
}

/** `header` is the first line, `body` what follows it, without blank lines and comments. */
export function readFlow(header: string, body: readonly string[]): { nodes: MermaidNode[]; edges: MermaidEdge[] } | null {
  const semi = header.indexOf(";");
  const head = (semi < 0 ? header : header.slice(0, semi)).trim().split(/[ \t]+/);
  if (head.length > 2 || (head.length === 2 && !DIRECTION.test(head[1]))) return null;
  const state: State = { nodes: new Map(), edges: [], groups: new Map(), members: 0 };
  try {
    if (semi >= 0) line(header.slice(semi + 1), state);
    for (const l of body) line(l, state);
  } catch (error) {
    if (error instanceof No) return null;
    throw error;
  }
  // A subgraph left open, or a line from or to a subgraph.
  if (state.group !== undefined || [...state.groups.keys()].some((id) => state.nodes.has(id))) return null;
  return { nodes: [...state.nodes.values()], edges: state.edges };
}
