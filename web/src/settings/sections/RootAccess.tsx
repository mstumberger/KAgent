// Root access: the root helper, how KAgent runs a root action, and what runs as root.
import { useStore } from "../../store";
import type { SectionProps } from "../registry";
import { Badge, GroupCard, Row, SectionPage } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import Select from "../Select";
import RootCard from "./RootCard";

/** A word of a shell command that works as written: quoted when it holds a character the shell would read. */
function shellWord(w: string): string {
  return /^[A-Za-z0-9_\/.@%+=:,-]+$/.test(w) ? w : `'${w.replace(/'/g, "'\\''")}'`;
}

export default function RootAccess({ title, description }: SectionProps) {
  const s = useStore();
  const settings = s.state?.settings;
  const { save } = useSettingPatch();
  const installed = s.state?.privHelper === "installed";

  return (
    <SectionPage title={title} description={description}>
      <GroupCard title="Root helper" description="Root actions need it: sysctl, modules, system services, packages, SMART, eBPF.">
        <Row label="Status">
          <Badge tone={installed ? "ok" : "bad"}>{s.state ? s.state.privHelper : "unknown"}</Badge>
        </Row>
        {!installed && (
          <p className="hint">
            Run <code>{shellWord(s.state?.daemonPath || "kagentd")} sudoers</code> in a terminal and paste the printed commands. KAgent never runs sudo itself.
          </p>
        )}
        <Row label="Privilege method" hint="How KAgent runs a root action.">
          <Select aria-label="Privilege method" value={settings?.privilege ?? "sudo"} onChange={(e) => void save("privilege", e.target.value)}>
            <option value="sudo">sudo -n (sudoers rule, no prompt)</option>
            <option value="pkexec">pkexec (password prompt each time)</option>
            <option value="none">none (no root actions)</option>
          </Select>
        </Row>
      </GroupCard>

      <RootCard />
    </SectionPage>
  );
}
