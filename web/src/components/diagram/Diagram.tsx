// A diagram in an answer (docs/specs/diagrams.md section 5): the marker's data is fetched once, checked again and drawn as SVG in
// the page. It is its own chunk, loaded at the first diagram. All text is set as text, so no frame is needed.
import { useEffect, useMemo, useState } from "react";
import { parseDiagram, type DiagramData } from "./data";
import DiagramFigure from "./DiagramFigure";
import MermaidDiagram from "./MermaidDiagram";
import "./diagram.css";

// A Mermaid fence is drawn from the same chunk.
export { MermaidDiagram };

const TOKEN_KEY = "kagent.token";

/** What was fetched: a diagram, `"missing"` (404), `"broken"` (not a diagram). A failed ask is not kept. */
type Got = DiagramData | "missing" | "broken";
const fetched = new Map<string, Promise<Got>>();

function diagramOf(id: string): Promise<Got> {
  const known = fetched.get(id);
  if (known) return known;
  const pending = fetch(`/api/diagrams/${id}`, { headers: { Authorization: `Bearer ${localStorage.getItem(TOKEN_KEY) ?? ""}` }, cache: "no-store" })
    .then(async (res): Promise<Got> => {
      if (res.status === 404) return "missing";
      if (!res.ok) throw new Error(`diagram ${id}: HTTP ${res.status}`);
      const raw: unknown = await res.json().catch(() => null);
      return parseDiagram(raw) ?? "broken";
    })
    .catch((error: unknown) => {
      fetched.delete(id);
      throw error;
    });
  fetched.set(id, pending);
  return pending;
}

/** The owner's edited diagram in their message (section 13.8): from the message's own data, read-only. */
export function Edited({ raw }: { raw: unknown }) {
  const d = useMemo(() => parseDiagram(raw), [raw]);
  return d ? <DiagramFigure d={d} badge="edited" /> : <div className="dg-note" role="note">diagram could not be drawn</div>;
}

export default function Diagram({ id }: { id: string }) {
  const [got, setGot] = useState<{ id: string; value: Got | "failed" } | null>(null);
  useEffect(() => {
    let alive = true;
    diagramOf(id).then(
      (value) => {
        if (alive) setGot({ id, value });
      },
      () => {
        if (alive) setGot({ id, value: "failed" });
      },
    );
    return () => {
      alive = false;
    };
  }, [id]);

  if (got?.id !== id) return <div className="dg-note" role="status" aria-label="diagram is loading" />;
  const d = got.value;
  if (typeof d === "string") {
    const said = d === "missing" ? "diagram no longer available" : d === "broken" ? "diagram could not be drawn" : "diagram could not be loaded";
    return <div className="dg-note" role="note">{said}</div>;
  }
  return <DiagramFigure d={d} id={id} />;
}
