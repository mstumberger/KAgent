// The place of a diagram in an answer: its code loads with the first one, and nothing that goes wrong in it (a chunk that does
// not load, a drawing that throws) takes the answer around it. React writes a caught error to the console, which the page reports.
import { Component, lazy, Suspense, type ReactNode } from "react";

const Diagram = lazy(() => import("./Diagram"));

class Guard extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  render() {
    return this.state.failed ? <div className="md-diagram-failed" role="note">diagram could not be drawn</div> : this.props.children;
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
