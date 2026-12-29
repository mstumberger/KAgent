// What moved off the first Workflows page and widens what runs may do is still said on it: checks that run without a sandbox,
// workers with the network, push and the pull request watch (ui-settings.md section 29). No list waits for this.
import { useStore } from "../../store";
import { GroupCard } from "../ui";
import LinkRow from "../parts/LinkRow";
import { useLoad } from "../useLoad";
import { workflowsApi, type SandboxView } from "./api";

const count = (n: number, what = "project") => `${n} ${what}${n === 1 ? "" : "s"}`;

/** What the sandboxes of the projects let through. A read that failed or has no answer is said: it is never the neutral line. */
function sandboxLine({ data, error }: { data: SandboxView | null; error: string }): string {
  if (error) return `The sandbox of your projects could not be read: ${error}`;
  if (!data) return "The sandbox of your projects is being read.";
  const projects = data.projects ?? [];
  const open = projects.filter((p) => p.mode === "unsandboxed").length;
  const boxed = projects.filter((p) => p.mode === "sandboxed");
  const workers = boxed.filter((p) => p.workerNetwork).length;
  const checks = boxed.filter((p) => (p.network ?? []).length > 0).length;
  const folders = boxed.filter((p) => (p.grants ?? []).length > 0).length;
  const said = [
    open > 0 && `Checks and workers' commands run without a sandbox, as you, in ${count(open)}.`,
    workers > 0 && `Workers may use the network in ${count(workers)}.`,
    checks > 0 && `A check may use the network in ${count(checks, "sandboxed project")}.`,
    folders > 0 && `Folders are granted in ${count(folders, "sandboxed project")}.`,
  ].filter(Boolean);
  return said.join(" ") || "What the checks and workers of a project may reach.";
}

export default function Elsewhere() {
  const settings = useStore().state?.settings;
  const workflows = settings?.workflows as { push?: { enabled?: boolean }; prReadiness?: { enabled?: boolean } } | undefined;
  const load = useLoad(workflowsApi.sandbox, []);
  const publish = [workflows?.push?.enabled === true && "Workflows may push a task's branch (each push asks you).", workflows?.prReadiness?.enabled === true && "Pull requests of runs are watched, read only."].filter(Boolean).join(" ");
  return (
    <GroupCard>
      <LinkRow text={sandboxLine(load)} linkLabel="Sandbox" section="workflow-sandbox" />
      <LinkRow text={publish || "Pushing, pull requests and the approved check commands."} linkLabel="Publishing" section="workflow-publish" />
      <LinkRow text="What your runs recorded, and the space a backtest needs." linkLabel="Scorecard" section="workflow-scorecard" />
    </GroupCard>
  );
}
