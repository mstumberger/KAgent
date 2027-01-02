// The place of a diagram in an answer: its code loads with the first one, and nothing that goes wrong in it (a chunk that does
// not load, a drawing that throws) takes the answer around it. React writes a caught error to the console, which the page reports.
import { Component, lazy, Suspense, type ReactNode } from "react";

const Diagram = lazy(() => import("./Diagram"));
const Edited = lazy(() => import("./Diagram").then((m) => ({ default: m.Edited })));
const Mermaid = lazy(() => import("./Diagram").then((m) => ({ default: m.MermaidDiagram })));

export class Guard extends Component<{ children: ReactNode; instead?: ReactNode }, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  render() {
    if (!this.state.failed) return this.props.children;
    return this.props.instead ?? <div className="md-diagram-failed" role="note">diagram could not be drawn</div>;
  }
}

export default function DiagramBlock({ id }: { id: string }) {
  return (
    <Guard key={id}>
      <Suspense fallback={<div role="status" aria-label="diagram is loading" />}>
        <Diagram id={id} />
      </Suspense>
    </Guard>
  );
}

/** The diagram of a message the owner made by editing one (section 13.8). */
export function EditedDiagram({ raw }: { raw: unknown }) {
  return (
    <Guard>
      <Suspense fallback={<div role="status" aria-label="diagram is loading" />}>
        <Edited raw={raw} />
      </Suspense>
    </Guard>
  );
}

/** A Mermaid fence: its code while the drawing loads, and whenever there is none. */
export function MermaidBlock({ source, code }: { source: string; code: ReactNode }) {
  return (
    <Guard key={source} instead={code}>
      <Suspense fallback={code}>
        <Mermaid source={source} code={code} />
      </Suspense>
    </Guard>
  );
}
