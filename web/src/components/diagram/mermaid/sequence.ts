// `sequenceDiagram` (docs/specs/diagrams.md section 12.4), line by line. Every line is understood or the whole source is `null`.
import type { Actor, Mark, Message, MessageKind } from "../data";
import { idsFor } from "./ids";
import { decode, length, unquote } from "./text";

const MAX_ACTORS = 12;
const MAX_MESSAGES = 40;
const MAX_MARKS = 80;
const MAX_DEPTH = 4;
const MAX_TEXT = 60;
/** Longer first at one place. `null` is an arrow that is not drawn. */
const ARROWS: readonly [string, MessageKind | null][] = [
  ["<<-->>", null], ["<<->>", null], ["-->>", "return"], ["->>", "call"], ["--x", "fail"], ["--)", "async"], ["-->", "return"],
  ["->", "call"], ["-x", "fail"], ["-)", "async"],
];
/** The word that divides a block, and the block it belongs to. */
const PARTS: Record<string, string> = { else: "alt", and: "par", option: "critical" };

export interface MermaidSequence { title?: string; actors: Actor[]; messages: Message[]; marks: Mark[] }

class No extends Error {}
const no = (): never => { throw new No(); };

/** `;` ends a statement, except where it ends an entity (`#59;`). */
function statements(line: string): string[] {
  const out: string[] = [];
  let start = 0;
  for (let i = line.indexOf(";"); i >= 0; i = line.indexOf(";", i + 1)) {
    if (/(?:&#|#|&)[a-z0-9]{1,7}$/.test(line.slice(Math.max(start, i - 10), i))) continue;
    out.push(line.slice(start, i));
    start = i + 1;
  }
  out.push(line.slice(start));
  return out.map((s) => s.trim()).filter(Boolean);
}

/** A text of a note or a block, at most 60 characters. */
function said(raw: string): string {
  const text = decode(raw);
  return text === null || length(text) > MAX_TEXT ? no() : text;
}

interface State {
  /** The name as written, and the actor's label. */
  names: Map<string, { label: string; declared: boolean }>;
  messages: { from: string; to: string; label: string; kind: MessageKind }[];
  marks: Mark[];
  blocks: string[];
  title?: string;
}

function actor(state: State, raw: string, alias?: string): string {
  const name = raw.trim();
  if (!name || /[<>]|@\{|\(\)|-[-)x]/.test(name)) no();
  const label = decode(unquote(alias ?? name)) || no();
  const known = state.names.get(name);
  if (!known) {
    if (state.names.size >= MAX_ACTORS) no();
    state.names.set(name, { label, declared: alias !== undefined });
  } else if (alias !== undefined) {
    // Declared again with another name, or named only after it was used.
    if (known.declared && known.label !== label) no();
    known.label = label;
    known.declared = true;
  }
  return name;
}

function mark(state: State, kind: Mark["kind"], text: string, over?: Pick<Mark, "actors" | "side">) {
  if (state.marks.length >= MAX_MARKS) no();
  state.marks.push({ before: state.messages.length, kind, text, ...over });
}

function note(state: State, rest: string) {
  const colon = rest.indexOf(":");
  const where = /^(left of|right of|over)[ \t]+(.+)$/i.exec((colon < 0 ? no() : rest.slice(0, colon)).trim()) ?? no();
  const side = where[1].toLowerCase() === "over" ? "over" : where[1].toLowerCase() === "left of" ? "left" : "right";
  const actors = where[2].split(",").map((a) => actor(state, a));
  if (actors.length > (side === "over" ? 2 : 1)) no();
  mark(state, "note", said(rest.slice(colon + 1)) || no(), { actors, side });
}

function message(state: State, text: string) {
  const colon = text.indexOf(":");
  const head = colon < 0 ? no() : text.slice(0, colon);
  let found: [number, string, MessageKind | null] | undefined;
  for (let i = 1; i < head.length && !found; i++) {
    const arrow = ARROWS.find(([a]) => head.startsWith(a, i));
    if (arrow) found = [i, ...arrow];
  }
  const [at, arrow, kind] = found ?? no();
  if (kind === null) no();
  let to = head.slice(at + arrow.length).trim();
  // Activation, which is only look.
  if (to.startsWith("+") || to.startsWith("-")) to = to.slice(1).trim();
  if (/^[>\\/|(]/.test(to) || /[-\\/|]$/.test(head.slice(0, at).trim())) no();
  if (state.messages.length >= MAX_MESSAGES) no();
  const from = actor(state, head.slice(0, at));
  state.messages.push({ from, to: actor(state, to), label: decode(text.slice(colon + 1)) || no(), kind: kind! });
}

function statement(state: State, text: string) {
  const word = /^[^\s:]*/.exec(text)![0];
  const rest = text.slice(word.length).trim();
  // A keyword is a word of its own: `loop->>api: x` is a message.
  const keyword = text.length === word.length || /^[ \t:]/.test(text.slice(word.length)) ? word.toLowerCase() : "";
  if (ARROWS.some(([a]) => rest.startsWith(a))) return message(state, text);
  if (keyword === "participant" || keyword === "actor") {
    const named = /^(.*?)[ \t]as[ \t](.*)$/.exec(rest);
    actor(state, named ? named[1] : rest, named ? named[2] : undefined);
  } else if (keyword === "title") state.title = decode(rest.replace(/^:/, "")) || no();
  else if (keyword === "autonumber") {
    if (!/^(off|[0-9. \t]*)$/.test(rest)) no();
  } else if (keyword === "activate" || keyword === "deactivate") actor(state, rest);
  else if (keyword === "note") note(state, rest);
  else if (["loop", "alt", "opt", "par", "critical", "break"].includes(keyword)) {
    if (state.blocks.length >= MAX_DEPTH) no();
    state.blocks.push(keyword);
    const label = said(rest);
    mark(state, "open", label ? `${keyword}: ${label}` : keyword);
  } else if (Object.hasOwn(PARTS, keyword)) {
    if (state.blocks[state.blocks.length - 1] !== PARTS[keyword]) no();
    const label = said(rest);
    mark(state, "part", label ? `${keyword}: ${label}` : keyword);
  } else if (keyword === "end" && !rest) mark(state, "close", `end of ${state.blocks.pop() ?? no()}`);
  else if (["box", "create", "destroy", "link", "links", "rect", "end"].includes(keyword)) no();
  else message(state, text);
}

/** `body` is what follows the header, without blank lines and comments. */
export function readSequence(body: readonly string[]): MermaidSequence | null {
  const state: State = { names: new Map(), messages: [], marks: [], blocks: [] };
  try {
    for (const line of body) for (const s of statements(line)) statement(state, s);
  } catch (error) {
    if (error instanceof No) return null;
    throw error;
  }
  if (state.blocks.length) return null;
  const ids = idsFor([...state.names.keys()]);
  return {
    title: state.title,
    actors: [...state.names].map(([name, a]) => ({ id: ids.get(name)!, label: a.label })),
    messages: state.messages.map((m) => ({ ...m, from: ids.get(m.from)!, to: ids.get(m.to)! })),
    marks: state.marks.map((m) => (m.actors ? { ...m, actors: m.actors.map((a) => ids.get(a.trim())!) } : m)),
  };
}
