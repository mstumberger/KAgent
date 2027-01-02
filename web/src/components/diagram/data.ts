// The checked data of a diagram (docs/specs/diagrams.md), as `GET /api/diagrams/:session/:id` answers it. The page checks the shape
// again before it draws: anything else is "diagram could not be drawn". Nothing here reaches a style, a class name or an address.
import { parseFlow } from "./flow/data";
import type { Flow } from "./flow/types";

export type { Flow };

export type Evidence = "measured" | "from_source" | "illustrative";
export type MessageKind = "call" | "return" | "async" | "fail";
export type SpanStatus = "ok" | "error" | "cancelled" | "running";
export type Unit = "us" | "ms" | "s";

/** What a diagram was drawn from (section 13.1): a file of the project or a workflow. */
export interface Source { file?: string; symbol?: string; workflow?: string }
export interface Actor { id: string; label: string; sub?: string }
export interface Message { from: string; to: string; label: string; kind: MessageKind }
/** A note or an edge of a block, drawn as a row of its own before the message `before` (section 12.6). Only the page makes
 *  them, from a Mermaid source: `parseDiagram` never does. */
export interface Mark {
  before: number;
  kind: "note" | "open" | "part" | "close";
  text: string;
  /** A note's actors, and where it stands. */
  actors?: string[];
  side?: "over" | "left" | "right";
}
export interface Span { id: string; name: string; start: number; end?: number; parent?: string; status: SpanStatus }

export type Sequence = { title: string; evidence: Evidence; source?: Source[]; type: "sequence"; actors: Actor[]; messages: Message[]; marks?: Mark[] };
/** `clock` and `now` are set by the page for what it draws itself (section 10.2), never by `parseDiagram`: times in seconds written
 *  as hours, minutes and seconds, and how far an open bar reaches. */
export type Waterfall = { title: string; evidence: Evidence; source?: Source[]; type: "waterfall"; unit: Unit; spans: Span[]; clock?: boolean; now?: number };
export type DiagramData = Sequence | Waterfall | Flow;

/** The evidence as the badge says it. */
export const EVIDENCE: Record<Evidence, string> = { measured: "measured", from_source: "from source", illustrative: "illustrative" };

const KINDS: readonly string[] = ["call", "return", "async", "fail"];
const STATUSES: readonly string[] = ["ok", "error", "cancelled", "running"];
const UNITS: readonly string[] = ["us", "ms", "s"];

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === "object" && v !== null && !Array.isArray(v);
/** A text of 1 to `max` characters (counted as characters, not as UTF-16 units). */
const text = (v: unknown, max: number): v is string => typeof v === "string" && v.length > 0 && [...v].length <= max;
const list = (v: unknown, min: number, max: number): v is unknown[] => Array.isArray(v) && v.length >= min && v.length <= max;
/** The daemon's limit too (`MAX_TIME`): an axis over a number without a limit has no end. */
const MAX_TIME = 1e12;
const time = (v: unknown): v is number => typeof v === "number" && v >= 0 && v <= MAX_TIME;

function actors(v: unknown): Actor[] | null {
  if (!list(v, 2, 12)) return null;
  const out: Actor[] = [];
  for (const a of v) {
    if (!isObj(a) || !text(a.id, 40) || !text(a.label, 60) || (a.sub !== undefined && !text(a.sub, 40))) return null;
    out.push({ id: a.id, label: a.label, sub: a.sub as string | undefined });
  }
  return new Set(out.map((a) => a.id)).size === out.length ? out : null;
}

function messages(v: unknown, ids: ReadonlySet<string>): Message[] | null {
  if (!list(v, 1, 40)) return null;
  const out: Message[] = [];
  for (const m of v) {
    if (!isObj(m) || !text(m.from, 40) || !text(m.to, 40) || !text(m.label, 60) || !KINDS.includes(m.kind as string)) return null;
    if (!ids.has(m.from) || !ids.has(m.to)) return null;
    out.push({ from: m.from, to: m.to, label: m.label, kind: m.kind as MessageKind });
  }
  return out;
}

function spans(v: unknown): Span[] | null {
  if (!list(v, 1, 200)) return null;
  const out: Span[] = [];
  for (const s of v) {
    if (!isObj(s) || !text(s.id, 40) || !text(s.name, 60) || !time(s.start) || !STATUSES.includes(s.status as string)) return null;
    if (s.end === undefined ? s.status !== "running" : !time(s.end) || s.end < s.start) return null;
    if (s.parent !== undefined && !text(s.parent, 40)) return null;
    out.push({ id: s.id, name: s.name, start: s.start, end: s.end as number | undefined, parent: s.parent as string | undefined, status: s.status as SpanStatus });
  }
  const parentOf = new Map(out.map((s) => [s.id, s.parent]));
  if (parentOf.size !== out.length) return null;
  // Every parent is a span, and no chain of parents loops: a chain is at most as long as the list.
  for (const s of out) {
    let at = s.parent;
    for (let steps = 0; at !== undefined; steps++) {
      if (!parentOf.has(at) || steps >= out.length) return null;
      at = parentOf.get(at);
    }
  }
  return out;
}

/** The `source` of a stored diagram: left out is none, `null` for anything else. */
function sources(v: unknown): Source[] | undefined | null {
  if (v === undefined) return undefined;
  if (!list(v, 0, 12)) return null;
  const out: Source[] = [];
  for (const s of v) {
    const opt = (x: unknown, max: number): x is string | undefined => x === undefined || text(x, max);
    if (!isObj(s) || !opt(s.file, 200) || !opt(s.symbol, 80) || !opt(s.workflow, 80) || (s.file === undefined) === (s.workflow === undefined)) return null;
    out.push({ file: s.file, symbol: s.symbol, workflow: s.workflow });
  }
  return out;
}

/** The diagram in `raw`, or `null` when it is not one. */
export function parseDiagram(raw: unknown): DiagramData | null {
  if (!isObj(raw) || raw.version !== 1 || !text(raw.title, 80) || !(typeof raw.evidence === "string" && Object.hasOwn(EVIDENCE, raw.evidence))) return null;
  const source = sources(raw.source);
  if (source === null) return null;
  const head = { title: raw.title, evidence: raw.evidence as Evidence, ...(source?.length ? { source } : {}) };
  if (raw.type === "sequence") {
    const a = actors(raw.actors);
    const m = a && messages(raw.messages, new Set(a.map((x) => x.id)));
    return a && m ? { ...head, type: "sequence", actors: a, messages: m } : null;
  }
  if (raw.type === "flow") {
    const f = parseFlow(raw.nodes, raw.edges);
    return f ? { ...head, type: "flow", ...f } : null;
  }
  if (raw.type === "waterfall") {
    const s = UNITS.includes(raw.unit as string) ? spans(raw.spans) : null;
    return s ? { ...head, type: "waterfall", unit: raw.unit as Unit, spans: s } : null;
  }
  return null;
}
