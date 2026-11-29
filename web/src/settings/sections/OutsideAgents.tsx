// Agents: other agents (Claude Code, Codex, Cursor...) that ask KAgent. Their tokens, what they may do, what they asked and what waits
// for you (agent-integration.md). Approval is only ever given here, by voice or on Telegram: never through the agent.
import { useCallback, useEffect, useState } from "react";
import { events } from "../../events";
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { agentsApi, type AgentsView } from "../agents/api";
import { RecentCard, WaitingCard } from "../agents/ActivityCards";
import { DefaultsCard } from "../agents/DefaultsCard";
import { TokensCard } from "../agents/TokensCard";
import "../agents/agents.css";

export default function OutsideAgents({ title, description }: SectionProps) {
  const { report } = useSettingPatch();
  const [view, setView] = useState<AgentsView | null>(null);
  const read = useCallback(() => {
    void agentsApi.view().then(setView, () => {});
  }, []);

  // The view when the page opens and after every agentsChanged event (a request, a proposal, a revoke in another window).
  useEffect(() => {
    read();
    const off = events.on((ev) => {
      if (ev.type === "agentsChanged" || ev.type === "settingsChanged") read();
    });
    return () => {
      off();
    };
  }, [read]);

  return (
    <SectionPage title={title} description={description}>
      <TokensCard view={view} reload={read} report={report} />
      <WaitingCard view={view} />
      <DefaultsCard view={view} reload={read} />
      <RecentCard view={view} />
    </SectionPage>
  );
}
