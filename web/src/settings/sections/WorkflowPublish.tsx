// Workflows -> Publishing: the push step (workflows.md section 30.3), the watch of a run's pull request (pr-readiness.md) and
// the check commands the owner approved.
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { Approvals } from "../workflows/Checks";
import PushCard from "../workflows/PushCard";
import ReadinessCard from "../workflows/ReadinessCard";
import "../workflows/workflows.css";

export default function WorkflowPublish({ title, description }: SectionProps) {
  const { report } = useSettingPatch();
  return (
    <SectionPage title={title} description={description}>
      <PushCard />
      <ReadinessCard />
      <Approvals round={0} onChanged={(m, bad) => report(m, bad)} />
    </SectionPage>
  );
}
