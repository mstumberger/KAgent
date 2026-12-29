// Tools and permissions -> All tools: every tool with its contract, and the owner's override of it.
import { useStore } from "../../store";
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import CardState from "../form/CardState";
import LinkRow from "../parts/LinkRow";
import { useTools } from "../tools/useTools";
import ToolContracts from "./ToolContracts";

export default function ToolList({ title, description }: SectionProps) {
  const settings = useStore().state?.settings;
  const { save } = useSettingPatch();
  const load = useTools();
  // One key per change; the daemon merges objects. Clearing sends `null`. The list follows: read it again.
  const setOverride = (tool: string, value: string) =>
    void save("toolOverrides", { [tool]: value || null }).then((r) => {
      if (r) load.reload();
    });

  return (
    <SectionPage title={title} description={description}>
      <LinkRow text={`A tool without an override follows the permission mode: ${settings?.permissionMode ?? "ask"}.`} linkLabel="Permissions" section="tools" />
      <CardState load={load}>
        <ToolContracts tools={load.data ?? []} overrides={settings?.toolOverrides ?? {}} onOverride={setOverride} />
      </CardState>
    </SectionPage>
  );
}
