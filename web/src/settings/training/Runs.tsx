// The list of runs (training.md section 15): name, state, counts, scores.
import { Badge, EmptyState, type BadgeTone } from "../ui";
import { stateWord, type RunSummary } from "./api";

const tone = (s: RunSummary["state"]): BadgeTone => (s === "done" ? "ok" : s === "failed" ? "bad" : s === "paused" || s === "cancelled" ? "warn" : "accent");

export default function Runs({ runs, onOpen }: { runs: RunSummary[]; onOpen: (id: string) => void }) {
  if (runs.length === 0) return <EmptyState title="No runs yet" hint={"\"Try the pipeline\" is a tiny run that exercises every step. A real run starts with \"New run\"."} />;
  return (
    <ul className="tr-runs" aria-label="Runs">
      {runs.map((r) => (
        <li key={r.id} data-id={r.id} data-state={r.state}>
          <button className="tr-run-row" onClick={() => onOpen(r.id)}>
            <span className="tr-run-name">{r.label}</span>
            <Badge tone={tone(r.state)}>{stateWord(r)}</Badge>
            {r.tryPipeline && <Badge tone="neutral">try</Badge>}
            <span className="hint">
              {r.counts.generated} samples, {r.counts.accepted} accepted, {r.counts.rejected} rejected{r.counts.skipped > 0 ? `, ${r.counts.skipped} skipped` : ""}
            </span>
            {r.model && <Badge tone={r.model.offered ? "ok" : "neutral"}>{r.model.offered ? "offered" : "not offered"}</Badge>}
          </button>
        </li>
      ))}
    </ul>
  );
}
