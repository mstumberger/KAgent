// The candidates side by side (workflows.md section 22.5): facts, one column per label. Everything a reviewer or a worker wrote is text
// (React escapes it). There is no winner, no score and no rank here, and no money.
import type { ReactNode } from "react";
import { usageCells, type CandidateFacts } from "./api";

export const who = (c: CandidateFacts): string => (c.worker ? `${c.worker.kind}:${c.worker.profile}${c.worker.model ? `, ${c.worker.model}` : ""}` : "");

function status(c: CandidateFacts): string {
  if (c.state === "queued") return "waiting for a free slot";
  if (c.state === "stopped") return "stopped before it started";
  if (c.state === "failed") return `could not start: ${c.reason}`;
  const word = c.taskState ?? "";
  return c.done ? (c.accepted ? "done, accepted by you" : "done") : word || "starting";
}

function Verdict({ c }: { c: CandidateFacts }) {
  if (!c.verdict) return <span className="rn-none">no verdict yet</span>;
  return (
    <div>
      <strong>{c.verdict === "pass" ? "pass" : "changes requested"}</strong>
      {c.findings.length > 0 && (
        <ul className="cmp-findings" aria-label={`Findings for ${c.label}`}>
          {c.findings.map((f, i) => (
            <li key={i} data-severity={f.severity}>
              <span className="rn-key">{f.severity}</span> {f.file ? `${f.file}${f.line > 0 ? `:${f.line}` : ""}: ` : ""}{f.what}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function Checks({ c }: { c: CandidateFacts }) {
  if (!c.checks) return <span className="rn-none">none run</span>;
  const failed = c.checks.lines.filter((l) => l.outcome !== "passed");
  return (
    <div>
      {c.checks.passed} passed, {c.checks.failed} failed
      {failed.length > 0 && <div className="rn-none">not passed: {failed.map((l) => l.name).join("; ")}</div>}
    </div>
  );
}

const parks = (c: CandidateFacts) => {
  const p = c.parks;
  const parts = [p.limit && `${p.limit} at a usage limit`, p.budget && `${p.budget} at a budget`, p.stall && `${p.stall} stalled`].filter(Boolean);
  return parts.length === 0 ? "none" : parts.join(", ");
};

export default function Table({ cs, reveal, kept }: { cs: CandidateFacts[]; reveal: boolean; kept: string | null }) {
  const row = (key: string, label: string, cell: (c: CandidateFacts) => ReactNode) => (
    <tr key={key} data-fact={key}>
      <th scope="row">{label}</th>
      {cs.map((c) => (
        <td key={c.label} data-label={c.label}>{cell(c)}</td>
      ))}
    </tr>
  );
  const u = (c: CandidateFacts) => usageCells(c.usage);
  return (
    <div className="cmp-scroll">
      <table className="cmp-table" aria-label="Candidates side by side">
        <thead>
          <tr>
            <th scope="col"><span className="cmp-corner">Facts</span></th>
            {cs.map((c) => (
              <th key={c.label} scope="col" data-label={c.label} data-kept={kept === c.label}>
                <div className="cmp-label">Candidate {c.label}{kept === c.label && <span className="cmp-kept" data-kept-badge={c.label}>Kept</span>}</div>
                {reveal && c.worker && <div className="cmp-who" data-who={c.label}>{who(c)}</div>}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {row("status", "Done?", (c) => <span data-state={c.taskState ?? c.state}>{status(c)}</span>)}
          {row("rounds", "Rounds", (c) => (c.state === "started" ? c.rounds : "-"))}
          {row("verdict", "Reviewer's verdict", (c) => <Verdict c={c} />)}
          {row("checks", "Checks run by KAgent", (c) => <Checks c={c} />)}
          {row("files", "Files changed", (c) => (c.lines ? c.lines.files : "-"))}
          {row("lines", "Lines added / removed", (c) => (c.lines ? `+${c.lines.added} / -${c.lines.removed}` : "-"))}
          {row("requests", "Requests", (c) => u(c).requests)}
          {row("tokens", "Tokens", (c) => u(c).tokens)}
          {row("minutes", "Minutes", (c) => u(c).minutes)}
          {row("parks", "Parks and stalls", parks)}
          {row("waiting", "Waiting for you", (c) => c.waiting ?? "no")}
        </tbody>
      </table>
    </div>
  );
}
