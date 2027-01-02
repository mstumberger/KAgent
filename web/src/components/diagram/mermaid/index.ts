// A ```mermaid fence as a diagram of ours (docs/specs/diagrams.md section 12): the whole source is understood and passes the
// page's own checks, or it is `null` and stays code. Pure: no React, no `eval`, time linear in the length.
import { parseDiagram, type DiagramData } from "../data";
import { readFlow } from "./flow";
import { idsFor } from "./ids";
import { readSequence } from "./sequence";
import { decode, refused, unquote } from "./text";

const MAX_SOURCE = 20_000;

/** The lines that mean something, and the title of the front matter; `null` for front matter or a directive that is not understood. */
function prepare(source: string): { lines: string[]; title?: string } | null {
  const all = source.replace(/\r\n?/g, "\n").split("\n").map((l) => l.trim());
  let i = all.findIndex((l) => l !== "");
  if (i < 0) return null;
  let title: string | undefined;
  if (all[i] === "---") {
    const indented = source.replace(/\r\n?/g, "\n").split("\n");
    let config = false;
    for (i++; i < all.length && all[i] !== "---"; i++) {
      // `config:` and what is indented under it is only look.
      if (config && /^[ \t]/.test(indented[i])) continue;
      config = all[i] === "config:";
      const named = /^title:(.*)$/.exec(all[i]);
      if (named) title = decode(unquote(named[1].trim().replace(/^'(.*)'$/, "$1"))) || undefined;
      else if (!config && all[i]) return null;
    }
    if (i++ >= all.length) return null;
  }
  const lines: string[] = [];
  for (; i < all.length; i++) {
    const l = all[i];
    if (l.startsWith("%%{")) {
      while (i < all.length && !all[i].includes("}%%")) i++;
      if (i >= all.length || !all[i].endsWith("}%%")) return null;
    } else if (l && !l.startsWith("%%")) lines.push(l);
  }
  return { lines, title };
}

function checked(source: string): DiagramData | null {
  if (source.length > MAX_SOURCE || refused(source.replace(/[\t\r\n]/g, " "))) return null;
  const read = prepare(source);
  if (!read?.lines.length) return null;
  const [header, ...body] = read.lines;
  const head = { version: 1, evidence: "illustrative" };
  if (header.replace(/;$/, "").trim() === "sequenceDiagram") {
    const s = readSequence(body);
    if (!s) return null;
    const d = parseDiagram({ ...head, type: "sequence", title: s.title ?? read.title ?? "Sequence", actors: s.actors, messages: s.messages });
    return d?.type === "sequence" && s.marks.length ? { ...d, marks: s.marks } : d;
  }
  if (!/^(flowchart|graph)(?=[ \t;]|$)/.test(header)) return null;
  const f = readFlow(header, body);
  if (!f) return null;
  const ids = idsFor(f.nodes.map((n) => n.id));
  return parseDiagram({
    ...head,
    type: "flow",
    title: read.title ?? "Flowchart",
    nodes: f.nodes.map((n) => ({ ...n, id: ids.get(n.id) })),
    edges: f.edges.map((e) => ({ ...e, from: ids.get(e.from), to: ids.get(e.to) })),
  });
}

/** The diagram of a Mermaid source, or `null`. */
export function parseMermaid(source: string): DiagramData | null {
  try {
    return checked(source);
  } catch {
    return null;
  }
}
