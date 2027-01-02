// A closed ```mermaid fence of an answer (diagrams.md section 12): drawn when the whole source is understood, else the code block
// it would be without this. Part of the diagram chunk.
import { useMemo, useState, type ReactNode } from "react";
import DiagramFigure from "./DiagramFigure";
import { parseMermaid } from "./mermaid";

export default function MermaidDiagram({ source, code }: { source: string; code: ReactNode }) {
  const d = useMemo(() => parseMermaid(source), [source]);
  const [shown, setShown] = useState(false);
  if (!d) return code;
  const toggle = (
    <button type="button" className="dg-button" aria-pressed={shown} onClick={() => setShown(!shown)}>
      {shown ? "Show drawing" : "Show code"}
    </button>
  );
  return <DiagramFigure d={d} badge="Mermaid" actions={toggle} body={shown ? code : undefined} />;
}
