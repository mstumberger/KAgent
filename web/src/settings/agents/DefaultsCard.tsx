// Settings -> Agents -> What agents may do: `settings.agents.allow`, the default of every token that has no list of its own.
import { GroupCard } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import type { AgentsView } from "./api";

export function DefaultsCard({ view, reload }: { view: AgentsView | null; reload: () => void }) {
  const { save } = useSettingPatch();
  if (!view) return null;
  const change = async (key: "read" | "propose", group: string) => {
    const now = view.defaults[key];
    const next = now.includes(group) ? now.filter((g) => g !== group) : [...now, group];
    await save("agents", { allow: { [key]: next } });
    reload();
  };
  const row = (key: "read" | "propose", label: string) => (
    <fieldset className="ag-groups" aria-label={label}>
      <legend>{label}</legend>
      {view.eligible.map((g) => (
        <label key={g} className="ag-group">
          <input type="checkbox" checked={view.defaults[key].includes(g)} onChange={() => void change(key, g)} />
          {g}
        </label>
      ))}
    </fieldset>
  );
  return (
    <GroupCard title="What agents may do" description="The default of every token without a list of its own. Only these groups can ever be listed: shell, security, router, desktop, memory, skills, KAgent's own settings, tokens, permissions, hooks, MCP servers and other agents never can, whatever is set here.">
      {row("read", "May call (read-only)")}
      {row("propose", "May propose (you decide each one)")}
      <p className="hint">
        Limits per token: {view.limits.requestsPerMinute} requests a minute, {view.limits.concurrentCalls} calls at once, {Math.round(view.limits.answerBytes / 1024)} KiB an answer.
      </p>
    </GroupCard>
  );
}
