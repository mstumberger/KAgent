// Tools and permissions -> Tool groups: the groups of a chat and of the MCP server. A tool of a group that is off is not offered.
import type { ToolView } from "../../api";
import { useStore } from "../../store";
import type { SectionProps } from "../registry";
import { GroupCard, SectionPage } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import CardState from "../form/CardState";
import LinkRow from "../parts/LinkRow";
import { useTools } from "../tools/useTools";
import { groupAbout, groupLabel } from "../groups";

export default function ToolGroups({ title, description }: SectionProps) {
  const settings = useStore().state?.settings;
  const { save } = useSettingPatch();
  const load = useTools();
  const tools = load.data ?? [];
  const chat = settings?.toolGroups ?? [];
  const mcp = settings?.mcpToolGroups ?? [];
  // Every group a tool is in, and the groups the settings name that no tool has now.
  const groups = [...new Set([...tools.map((t) => t.group), ...chat, ...mcp])].sort();
  // An empty chat list means every group and an unset MCP list the daemon's default:
  // `/api/tools` says which groups are really on.
  const groupsOn = (list: string[], flag: (t: ToolView) => boolean | undefined) =>
    list.length ? list : groups.filter((g) => tools.some((t) => t.group === g && flag(t) === true));
  const chatOn = groupsOn(chat, (t) => t.enabled);
  const mcpOn = groupsOn(mcp, (t) => t.mcp);
  const toggle = (list: string[], g: string) => (list.includes(g) ? list.filter((x) => x !== g) : [...list, g]);
  // `enabled` and `mcp` of a tool follow the groups: read the list again after a save.
  const saveGroups = (key: string, next: string[]) =>
    void save(key, next).then((r) => {
      if (r) load.reload();
    });

  const chips = (list: string[], key: string) => (
    <div className="chips">
      {groups.map((g) => (
        <label key={g} className={`chip${list.includes(g) ? " on" : ""}`} title={groupAbout(g)}>
          <input type="checkbox" checked={list.includes(g)} onChange={() => saveGroups(key, toggle(list, g))} /> {groupLabel(g)}
        </label>
      ))}
    </div>
  );

  return (
    <SectionPage title={title} description={description}>
      <LinkRow text={`A call of these tools follows the permission mode: ${settings?.permissionMode ?? "ask"}.`} linkLabel="Permissions" section="tools" />
      <GroupCard title="Tool groups for chat" description="The groups the agent may call in a conversation. A tool of a group that is off is not offered to the model.">
        <CardState load={load}>{chips(chatOn, "toolGroups")}</CardState>
      </GroupCard>

      <GroupCard title="Tool groups for MCP" description="The groups other agents can use over MCP, with the approvals made in Permissions.">
        <p className="hint">
          <code>claude mcp add kagent -- kagentd mcp</code> lets Claude Code use them.
        </p>
        <CardState load={load}>{chips(mcpOn, "mcpToolGroups")}</CardState>
      </GroupCard>
    </SectionPage>
  );
}
