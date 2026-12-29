// Tools and permissions -> Permissions: the permission mode, the allowed commands of the shell tool (allow-list.md) and the
// always-allow rules of the other tools. The tool groups, the contracts with their overrides and the limits of a turn are the other pages.
import { useStore } from "../../store";
import type { SectionProps } from "../registry";
import { GroupCard, Row, SectionPage } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { AllowListCard } from "../allow/AllowListCard";
import LinkRow from "../parts/LinkRow";

const MODES = ["read-only", "ask", "trusted", "full"];

export default function Tools({ title, description }: SectionProps) {
  const settings = useStore().state?.settings;
  const { save, report } = useSettingPatch();
  const mode = settings?.permissionMode ?? "ask";
  const rules = settings?.rules ?? [];
  // A rule of the shell tool allows nothing since the allow list (allow-list.md section 7): only the other tools' are shown.
  const kept = rules.map((r, i) => ({ r, i })).filter(({ r }) => r.tool !== "shell");
  // Set on "All tools", but it widens what runs: it is said here too.
  const allowed = Object.values(settings?.toolOverrides ?? {}).filter((v) => v === "allow").length;

  return (
    <SectionPage title={title} description={description}>
      <GroupCard title="Permission mode" description="How KAgent decides whether a tool call runs. The header and the tray menu have the same choice.">
        <Row label="Mode" stacked>
          <div className="row" role="group" aria-label="Permission mode">
            {MODES.map((m) => (
              <button key={m} className={m === mode ? "primary" : ""} aria-pressed={m === mode} disabled={m === mode} onClick={() => void save("permissionMode", m)}>
                {m}
              </button>
            ))}
          </div>
        </Row>
        <p className="hint ui-note">
          read-only denies every mutating call; ask shows approval cards (answer them by click or, in a voice session, by saying "yes" / "no"; root actions need
          "approve"); trusted auto-allows unprivileged changes but still asks for typing into terminals, messages and reboots; full control runs everything without
          asking except root (sudo) actions.
        </p>
      </GroupCard>

      <AllowListCard report={report} />

      <GroupCard
        title="Always-allow rules"
        description="Made when you answer a card of a tool other than the shell with &quot;always allow&quot;. Each lets one tool run one kind of call without a card. A shell command's Always adds an allowed command above."
      >
        {kept.length === 0 && <div className="hint">none yet</div>}
        <div className="ui-rules">
          {kept.map(({ r, i }) => (
            <div key={`${r.tool}:${r.prefix}`} className="ui-rule">
              <span>
                {r.tool}: <code>{r.prefix}...</code>
              </span>
              <button className="danger" onClick={() => void save("rules", rules.filter((_, j) => j !== i))}>
                remove
              </button>
            </div>
          ))}
        </div>
      </GroupCard>

      <LinkRow text={allowed > 0 ? `Tools with an override set to allow: ${allowed}.` : "Per-tool overrides are set for each tool."} linkLabel="All tools" section="tool-list" />
      <LinkRow text="Which tools a chat and MCP may call is set by group." linkLabel="Tool groups" section="tool-groups" />
    </SectionPage>
  );
}
