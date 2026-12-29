// Workflows -> Scorecard (workflows.md section 18), and the free space a backtest needs (section 32.5).
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import BacktestCard from "../workflows/BacktestCard";
import Scorecard from "../workflows/Scorecard";
import "../workflows/workflows.css";

export default function WorkflowScorecard({ title, description }: SectionProps) {
  const { report } = useSettingPatch();
  return (
    <SectionPage title={title} description={description}>
      <Scorecard onChanged={(m, bad) => report(m, bad)} />
      <BacktestCard />
    </SectionPage>
  );
}
