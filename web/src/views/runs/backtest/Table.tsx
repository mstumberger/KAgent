// The facts of a backtest side by side (workflows.md section 32.6): per source run and task, the recorded numbers of the source and of its
// replay. What was not reported says so and is never 0; a total counts only the pairs where both sides have the number.
import type { Detail, Metric, Numbers } from "./api";

const COLUMNS: { key: Metric; label: string }[] = [
  { key: "rounds", label: "Rounds" },
  { key: "firstPass", label: "First pass" },
  { key: "checksFailed", label: "Checks failed" },
  { key: "attempts", label: "Attempts" },
  { key: "requests", label: "Requests" },
  { key: "tokens", label: "Tokens" },
  { key: "seconds", label: "Minutes" },
];

const minutes = (s: number) => (s / 60).toFixed(1);

function Value({ n, metric, total }: { n: number | string | null; metric?: Metric; total?: boolean }) {
  if (n === null) return <span className="bt-missing">not reported</span>;
  if (metric === "seconds" && typeof n === "number") return <>{minutes(n)}</>;
  if (metric === "firstPass" && !total) return <>{n === 1 ? "yes" : "no"}</>;
  return <>{n}</>;
}

function Side({ numbers }: { numbers: Numbers }) {
  return (
    <>
      <td><Value n={numbers.outcome} /></td>
      {COLUMNS.map((c) => (
        <td key={c.key} data-metric={c.key}><Value n={numbers[c.key]} metric={c.key} /></td>
      ))}
    </>
  );
}

export default function Table({ detail, onRun }: { detail: Detail; onRun: (id: string) => void }) {
  const { facts, titles, minSamples } = detail;
  if (facts.lines.length === 0) return <p className="rn-none">No recorded numbers yet.</p>;
  return (
    <>
      <h3>Task by task</h3>
      <div className="cmp-scroll">
        <table className="cmp-table" aria-label="Source and replay, task by task">
          <thead>
            <tr>
              <th scope="col">Run, task, role</th>
              <th scope="col">Side</th>
              <th scope="col">Outcome</th>
              {COLUMNS.map((c) => (
                <th key={c.key} scope="col">{c.label}</th>
              ))}
            </tr>
          </thead>
          {facts.lines.map((l) => (
            <tbody key={`${l.source} ${l.task} ${l.role}`} data-line={`${l.source}/${l.task}/${l.role}`}>
              <tr data-side="source">
                <th scope="rowgroup" rowSpan={2}>
                  {titles[l.source] ?? l.source}
                  <br />
                  {l.task}, {l.role}
                </th>
                <td><button type="button" className="bt-link" onClick={() => onRun(l.source)}>Source</button></td>
                <Side numbers={l.before} />
              </tr>
              <tr data-side="replay">
                <td>{l.replay ? <button type="button" className="bt-link" onClick={() => onRun(l.replay!)}>Replay</button> : <span className="bt-missing">no replay</span>}</td>
                <Side numbers={l.after} />
              </tr>
            </tbody>
          ))}
        </table>
      </div>
      <h3>Totals</h3>
      <p className="rn-none">Sums over the task pairs where both sides have the number. These are counts, not verdicts; with fewer than {minSamples} pairs there is too little to compare.</p>
      <div className="cmp-scroll">
        <table className="cmp-table" aria-label="Totals">
          <thead>
            <tr>
              <th scope="col">Role, number</th>
              <th scope="col">Source</th>
              <th scope="col">Replay</th>
              <th scope="col">Pairs</th>
            </tr>
          </thead>
          <tbody>
            {facts.totals.map((t) => (
              <tr key={`${t.role} ${t.metric}`} data-total={`${t.role}/${t.metric}`}>
                <th scope="row">{t.role}, {COLUMNS.find((c) => c.key === t.metric)?.label.toLowerCase()}</th>
                <td><Value n={t.before} metric={t.metric} total /></td>
                <td><Value n={t.after} metric={t.metric} total /></td>
                <td>{t.pairs} of {t.pairs + t.missing} pairs{t.tooFew ? ", too few to compare" : ""}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}
