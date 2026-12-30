// What the owner can do with one finding besides deciding about it (security-checks.md section 20): look again, make a ticket in a
// project he picks, and download it.
import { useState } from "react";
import Select from "../Select";
import { Badge } from "../ui";
import { secApi, why, type Finding } from "./api";
import Downloads from "./Downloads";
import { moment, RETEST } from "./words";

export interface ProjectChoice {
  path: string;
  name: string;
}

export default function FindingActions({ finding, projects, onChanged, onRetest }: { finding: Finding; projects: ProjectChoice[]; onChanged: () => void; onRetest: () => Promise<unknown> }) {
  const [project, setProject] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [made, setMade] = useState("");

  const act = (run: () => Promise<unknown>) => {
    setBusy(true);
    setError("");
    setMade("");
    run().then(
      () => {
        setBusy(false);
        onChanged();
      },
      (e: unknown) => {
        setBusy(false);
        setError(why(e));
      },
    );
  };
  const ticket = () =>
    act(async () => {
      const answer = await secApi.ticket(finding.id, project);
      setMade(answer.created ? `Ticket ${answer.ticket} was made.` : `It already has an open ticket: ${answer.ticket}.`);
    });
  const older = finding.retestsTotal - finding.retests.length;

  return (
    <>
      <div className="sc-actions">
        <button type="button" disabled={busy} onClick={() => act(onRetest)}>
          Retest
        </button>
        <Select aria-label="Project for the ticket" value={project} onChange={(e) => setProject(e.target.value)}>
          <option value="">Choose a project</option>
          <option value="inbox">Inbox</option>
          {projects.map((p) => (
            <option key={p.path} value={p.path}>
              {p.name}
            </option>
          ))}
        </Select>
        <button type="button" disabled={busy || !project} onClick={ticket}>
          Make a ticket
        </button>
        {finding.ticket && <span className="hint sc-ticket">Ticket: {finding.ticket}</span>}
      </div>
      {made && (
        <p className="hint" role="status">
          {made}
        </p>
      )}
      {error && (
        <p className="ui-inline-bad" role="alert">
          {error}
        </p>
      )}
      {finding.retests.length > 0 && (
        <div className="sc-retests">
          <p className="hint">Retests, newest first</p>
          <ul aria-label="Retests">
            {finding.retests.map((r) => {
              const result = RETEST[r.result] ?? { word: r.result, tone: "warn" as const };
              return (
                <li key={r.id}>
                  <span>{moment(r.at)}</span> <Badge tone={result.tone}>{result.word}</Badge> <span className="hint">{r.reason}</span>
                </li>
              );
            })}
          </ul>
          {older > 0 && <p className="hint">{older} older ones are not kept.</p>}
        </div>
      )}
      <Downloads of="findings" id={finding.id} label="Download this finding" />
    </>
  );
}
