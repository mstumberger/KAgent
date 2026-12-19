// The card "Mirror tickets to Jira" of Settings -> Time tracker (tickets.md section 16.1): the switch that lets a ticket's pane make one
// Jira issue of it and push its text again, each time by your own click after a confirmation (off by default), the project and the issue
// type. Only this screen changes them: the assistant cannot.
import { useStore } from "../../store";
import { GroupCard, Row, Toggle } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";

const PROJECT = /^[A-Z][A-Z0-9]{1,9}$/;

export default function Mirror() {
  const m = useStore().state?.settings?.tickets?.jiraMirror ?? {};
  const { save } = useSettingPatch();
  const on: boolean = m.enabled ?? false;
  const [project, setProject, d1] = useDraft(m.project ?? "");
  const [type, setType, d2] = useDraft(m.issueType ?? "Task");
  const projectOk = project.trim() === "" ? !on : PROJECT.test(project.trim());
  const typeOk = type.trim().length >= 1 && type.trim().length <= 60;
  return (
    <GroupCard
      title="Mirror tickets to Jira"
      description="Off by default. When on, a ticket's pane can make one Jira issue of that ticket and send its title and description again, each time by your own click after a confirmation that shows exactly what is sent. Jira's status and summary are only shown, never written into the ticket. KAgent never deletes or moves an issue, and its assistant cannot switch this on."
    >
      <Row label="Mirror tickets to Jira" hint={PROJECT.test((m.project ?? "").trim()) ? "Uses the Jira backend above (REST makes issues)." : "Set the project first."}>
        <span data-testid="mirror-switch">
          <Toggle title="Mirror tickets to Jira" checked={on} onChange={(enabled) => void save("tickets", { jiraMirror: { enabled } })} />
        </span>
      </Row>
      <Row label="Jira project" hint="The key of the project the issues are made in, like KA.">
        <input aria-label="Jira project" data-testid="mirror-project" value={project} onChange={(e) => setProject(e.target.value.toUpperCase())} style={{ width: 110 }} />
      </Row>
      <Row label="Issue type" hint="The name of the issue type, like Task.">
        <input aria-label="Issue type" data-testid="mirror-type" value={type} onChange={(e) => setType(e.target.value)} style={{ width: 140 }} />
      </Row>
      <div className="row">
        <button className="primary" data-testid="mirror-save" disabled={!(d1 || d2) || !projectOk || !typeOk} onClick={() => void save("tickets", { jiraMirror: { project: project.trim(), issueType: type.trim() } })}>
          Save
        </button>
        {!projectOk && <span className="ui-inline-bad">A project key like KA: a capital letter, then 1 to 9 capitals or digits.</span>}
        {!typeOk && <span className="ui-inline-bad">1 to 60 characters.</span>}
      </div>
    </GroupCard>
  );
}
