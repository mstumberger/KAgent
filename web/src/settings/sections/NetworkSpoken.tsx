// Settings -> Network: which network alerts are said in an open voice session (network-guard.md section 13.3, netguard.spoken).
import { useStore } from "../../store";
import Dropdown from "../Dropdown";
import { Field, GroupCard } from "../ui";
import { useSettingPatch } from "../useSettingPatch";

const CHOICES = [
  { value: "off", label: "Off: say none" },
  { value: "high", label: "High only (default)" },
  { value: "review", label: "Review and high" },
];
const CAPS = Array.from({ length: 10 }, (_, i) => ({ value: String(i + 1), label: String(i + 1) }));

export default function NetworkSpoken() {
  const netguard = useStore().state?.settings?.netguard;
  const { save } = useSettingPatch();
  const spoken = netguard?.spoken ?? "high";
  const cap = String(netguard?.spokenPer10Min ?? 3);
  return (
    <GroupCard title="Spoken network alerts" description="Said in an open voice session at a pause, never over speech. Quiet hours keep review alerts silent, never high ones.">
      <Field label="Say out loud" hint="Each is one fixed sentence; names from the network are only quoted in it.">
        <Dropdown ariaLabel="Spoken network alerts" value={spoken} options={CHOICES} onChange={(v) => void save("netguard", { spoken: v })} />
      </Field>
      <Field label="At most in 10 minutes" hint="More are folded into one sentence: and N more.">
        <Dropdown ariaLabel="Spoken network alerts in 10 minutes" value={cap} options={CAPS} disabled={spoken === "off"} onChange={(v) => void save("netguard", { spokenPer10Min: Number(v) })} />
      </Field>
    </GroupCard>
  );
}
