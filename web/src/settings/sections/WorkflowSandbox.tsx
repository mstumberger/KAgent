// Workflows -> Sandbox (workflows.md section 23.8): what the checks and the workers of each project may reach.
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import LinkRow from "../parts/LinkRow";
import { SandboxCard } from "../workflows/Sandbox";
import "../workflows/workflows.css";

export default function WorkflowSandbox({ title, description }: SectionProps) {
  const { report } = useSettingPatch();
  return (
    <SectionPage title={title} description={description}>
      <SandboxCard round={0} onChanged={(m, bad) => report(m, bad)} />
      <LinkRow text="The check commands you approved are listed and revoked there." linkLabel="Publishing" section="workflow-publish" />
    </SectionPage>
  );
}
