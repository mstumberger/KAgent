// What moved off the first Workflows page and widens what runs may do is still said on it: checks that run without a sandbox,
// workers with the network, push and the pull request watch (ui-settings.md section 29). No list waits for this.
import { useStore } from "../../store";
import { GroupCard } from "../ui";
import LinkRow from "../parts/LinkRow";
import { useLoad } from "../useLoad";
import { workflowsApi } from "./api";

const count = (n: number) => `${n} project${n === 1 ? "" : "s"}`;

export default function Elsewhere() {
  const settings = useStore().state?.settings;
  const workflows = settings?.workflows as { push?: { enabled?: boolean }; prReadiness?: { enabled?: boolean } } | undefined;
  const load = useLoad(workflowsApi.sandbox, []);
  const projects = load.data?.projects ?? [];
  const open = projects.filter((p) => p.mode === "unsandboxed").length;
  const network = projects.filter((p) => p.mode === "sandboxed" && p.workerNetwork).length;
  const sandbox = [open > 0 && `Checks run without a sandbox, as you, in ${count(open)}.`, network > 0 && `Workers may use the network in ${count(network)}.`].filter(Boolean).join(" ");
  const publish = [workflows?.push?.enabled === true && "Workflows may push a task's branch (each push asks you).", workflows?.prReadiness?.enabled === true && "Pull requests of runs are watched, read only."].filter(Boolean).join(" ");
  return (
    <GroupCard>
      <LinkRow text={sandbox || "What the checks and workers of a project may reach."} linkLabel="Sandbox" section="workflow-sandbox" />
      <LinkRow text={publish || "Pushing, pull requests and the approved check commands."} linkLabel="Publishing" section="workflow-publish" />
      <LinkRow text="What your runs recorded, and the space a backtest needs." linkLabel="Scorecard" section="workflow-scorecard" />
    </GroupCard>
  );
}
