// The two drawings of a run (docs/specs/diagrams.md section 10). Their code loads with the first one, as a diagram of an answer
// does, and nothing that goes wrong in it takes the page with it.
import { lazy, Suspense, type ComponentProps } from "react";
import { Guard } from "../../components/diagram/DiagramBlock";

const Graph = lazy(() => import("./RunGraph"));
const Time = lazy(() => import("./RunTime"));

const loading = <div role="status" aria-label="diagram is loading" />;

export function RunGraph(props: ComponentProps<typeof Graph>) {
  return (
    <Guard key={props.run.id}>
      <Suspense fallback={loading}>
        <Graph {...props} />
      </Suspense>
    </Guard>
  );
}

/** Nothing is loaded while no task has started. */
export function RunTime(props: ComponentProps<typeof Time>) {
  if (!props.run.tasks.some((t) => t.startedAt || t.attempts?.length)) return null;
  return (
    <Guard key={props.run.id}>
      <Suspense fallback={loading}>
        <Time {...props} />
      </Suspense>
    </Guard>
  );
}
