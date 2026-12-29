// Out of the Inbox (factory.md section 12.11): a ticket of the Inbox never starts by a move, so it is made again in a project, with a new
// key, and closed here. The daemon takes this from the window only and decides what may start afterwards.
import { useState } from "react";
import Select from "../../settings/Select";
import { errorMessage, type Kind, type MoveBody, type Ticket } from "./api";

export interface MoveProject {
  value: string;
  label: string;
}

interface Props {
  ticket: Ticket;
  projects: MoveProject[];
  onMove: (key: string, body: MoveBody) => Promise<void>;
}

/** The daemon's rule, by the folder's name: a `self` ticket is for the project KAgent only. */
const isKAgent = (path: string) => path.split("/").filter(Boolean).pop()?.toLowerCase() === "kagent";

export default function MoveOut({ ticket, projects, onMove }: Props) {
  const [project, setProject] = useState("");
  const [kind, setKind] = useState<Kind>("project");
  const [done, setDone] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const lines = done.split("\n").map((l) => l.trim()).filter(Boolean);
  // Lines the ticket has are copied as they are; lines typed here are the owner's and replace them.
  const wantsDone = ticket.doneWhen.length === 0;
  const chosen: Kind = kind === "self" && !isKAgent(project) ? "project" : kind;
  const move = async () => {
    setBusy(true);
    try {
      await onMove(ticket.key, { project, kind: chosen, ...(lines.length > 0 ? { doneWhen: lines } : {}) });
    } catch (e) {
      setError(errorMessage(e));
      setBusy(false);
    }
  };
  return (
    <div className="tk-field tk-moveout" role="group" aria-label="Move to project">
      <span>Move to project</span>
      <p className="tk-desk-reason">A ticket of the Inbox is planned by no move. It is made again in the project, with a new key, and closed here. Notes, links and the parent are not copied.</p>
      <div className="tk-grid">
        <label className="tk-field" htmlFor="tk-move-project">
          <span>Project</span>
          <Select id="tk-move-project" value={project} onChange={(e) => setProject(e.target.value)}>
            <option value="">Pick a project</option>
            {projects.map((p) => (
              <option key={p.value} value={p.value}>{p.label}</option>
            ))}
          </Select>
        </label>
        <label className="tk-field" htmlFor="tk-move-kind">
          <span>As</span>
          <Select id="tk-move-kind" value={chosen} onChange={(e) => setKind(e.target.value as Kind)}>
            <option value="project">Work in a project</option>
            {isKAgent(project) && <option value="self">KAgent itself</option>}
            <option value="machine">This computer</option>
          </Select>
        </label>
      </div>
      {!wantsDone && (
        <div className="tk-desk-reason" data-testid="tk-move-copied">
          Done when, copied as it is:
          <ul>
            {ticket.doneWhen.map((l, i) => (
              <li key={i}>{l}</li>
            ))}
          </ul>
        </div>
      )}
      <label className="tk-field" htmlFor="tk-move-done">
        <span>{wantsDone ? "Done when (one line each)" : "Or your own lines, which replace these"}</span>
        <textarea id="tk-move-done" rows={2} value={done} onChange={(e) => setDone(e.target.value)} />
      </label>
      {error && <div className="tk-error" role="alert">{error}</div>}
      <div className="tk-desk-actions">
        <button type="button" disabled={busy || !project || (wantsDone && lines.length === 0)} onClick={() => void move()}>Move</button>
      </div>
    </div>
  );
}
