// The To do column's line (factory.md section 12.11): where a move there starts the plan, and a link to the switch where it does not.
import { patch, showView } from "../../store";

export interface HintProject {
  path: string;
  name: string;
  on: boolean;
}

function openSwitch(path: string) {
  patch({ projectFolder: path });
  showView("settings", "projects");
}

export default function TodoHint({ projects }: { projects: HintProject[] }) {
  if (projects.length === 0) return null;
  const on = projects.filter((p) => p.on);
  const off = projects.filter((p) => !p.on);
  const many = projects.length > 1;
  return (
    <div className="tk-hint">
      {on.length > 0 && <p data-hint="on">Moving a ticket here starts its plan{many ? ` in ${on.map((p) => p.name).join(", ")}` : ""}.</p>}
      {off.map((p) => (
        <p key={p.path} data-hint="off">
          {many ? `${p.name}: a` : "A"} move here starts nothing.{" "}
          <button type="button" className="tk-linkbtn" aria-label={`Switch on starting work for ${p.name}`} onClick={() => openSwitch(p.path)}>Switch it on</button>
        </p>
      ))}
    </div>
  );
}
