// The two switches (security-checks.md section 4). Letting cloud models read findings asks first: paths and names leave this machine.
import { useState } from "react";
import { Confirm, GroupCard, Row, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";

export default function SwitchCard({ enabled, cloudReports, onSaved }: { enabled: boolean; cloudReports: boolean; onSaved: () => void }) {
  const { save } = useSettingPatch();
  const [asking, setAsking] = useState(false);
  const put = async (patch: { enabled?: boolean; cloudReports?: boolean }) => {
    await save("seccheck", patch);
    onSaved();
  };
  return (
    <GroupCard title="Security checks" description="KAgent looks for weak spots in things you own and prove are yours. It only reads and tells you what it found: it never breaks in or changes anything.">
      <Row label="Use security checks" hint="Off: nothing is checked and the chat agent has no tool for it. Only you can change this, here.">
        <Toggle title="Use security checks" checked={enabled} onChange={(v) => void put({ enabled: v })} />
      </Row>
      <Row label="Cloud models may read findings" hint="Off: a model that is not on this computer learns only how many findings there are, not what or where.">
        <Toggle title="Cloud models may read findings" checked={cloudReports} onChange={(v) => (v ? setAsking(true) : void put({ cloudReports: false }))} />
      </Row>
      {asking && (
        <Confirm
          danger
          title="Let cloud models read findings?"
          body="File paths, website names, error texts and what was found would then be sent to the provider of the model you chat with, and kept there under its rules."
          confirmLabel="Allow"
          onCancel={() => setAsking(false)}
          onConfirm={() => {
            setAsking(false);
            void put({ cloudReports: true });
          }}
        />
      )}
    </GroupCard>
  );
}
