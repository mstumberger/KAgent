// The frame of one item of a page, opened from the harness.
import DetailPage from "../src/settings/parts/DetailPage";
import { Badge, GroupCard } from "../src/settings/ui";

export default function DetailDemo({ onBack }: { onBack: () => void }) {
  return (
    <DetailPage back={{ label: "providers", onBack }} title="One provider" state={<Badge tone="ok">Connected</Badge>} actions={<button type="button">Test</button>}>
      <GroupCard title="Models">
        <p className="hint">The models of this provider.</p>
      </GroupCard>
    </DetailPage>
  );
}
