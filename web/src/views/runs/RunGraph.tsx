// A run's plan as a graph (docs/specs/diagrams.md section 10.1), with the line about the chosen task. The data is made again only
// when something drawn changed, so a run that is read again keeps the choice, the zoom and the scroll.
import { useMemo, useState } from "react";
import DiagramFigure from "../../components/diagram/DiagramFigure";
import type { Flow } from "../../components/diagram/flow/types";
import { planFlow } from "./graphData";
import { taskWord, workerOfTask } from "./model";
import { runOver } from "./timeData";
import type { Run } from "./apiTypesRun";

/** The middle column is narrow: a plan opens whole down to half size, so no task hides at the side. */
const OPEN_LEAST = 0.5;

interface Props {
  run: Run;
  onOpenWorker: (session: string, title: string) => void;
  onOpenChanges: (task: string) => void;
}

export default function RunGraph({ run, onOpenWorker, onOpenChanges }: Props) {
  const flow = planFlow(run.tasks, `Plan: ${run.title}`);
  const drawn = JSON.stringify(flow);
  const d = useMemo(() => JSON.parse(drawn) as Flow | null, [drawn]);
  const [chosen, setChosen] = useState<string | null>(null);
  if (!d) return <p className="rn-none rn-graph-large">This plan is too large to draw; use the table.</p>;
  const task = run.tasks.find((t) => t.id === chosen);
  const worker = task ? workerOfTask(task) : null;
  return (
    <div className="rn-graph">
      <DiagramFigure d={d} badge={runOver(run.state) ? "measured" : "live"} onChosen={setChosen} least={OPEN_LEAST} />
      {task && (
        <div className="rn-chosen" data-chosen-task={task.id}>
          <span className="rn-chosen-words"><span className="rn-id">{task.id}</span> {task.title} <span className="rn-none">{taskWord(task.state)}</span></span>
          {worker && <button type="button" className="rn-link" onClick={() => onOpenWorker(worker, `${task.id}`)}>Open worker</button>}
          {task.changedFiles.length > 0 || task.files.length > 0 ? <button type="button" className="rn-link" onClick={() => onOpenChanges(task.id)}>Changes</button> : null}
        </div>
      )}
    </div>
  );
}
