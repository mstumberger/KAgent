// Settings -> Workflows -> Publishing, Push (workflows.md section 30.3): the owner's switch for the push step, off by default, the prefix of the
// branches KAgent pushes and the protected branches. The built-in ones always apply; the owner's list adds to them. Each push still
// asks him on the run's page.
import { useEffect, useState } from "react";
import { useStore } from "../../store";
import { GroupCard, Row, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";

interface PushSettings {
  enabled?: boolean;
  prefix?: string;
  protected?: string[];
}

const BUILT_IN = ["main", "master", "develop", "release/*", "trunk"];

export default function PushCard() {
  const settings = useStore().state?.settings;
  const { save, busy } = useSettingPatch();
  const push = ((settings?.workflows as { push?: PushSettings } | undefined)?.push ?? {}) as PushSettings;
  const [prefix, setPrefix] = useState(push.prefix ?? "kagent/");
  const [extra, setExtra] = useState((push.protected ?? []).join(", "));
  useEffect(() => {
    setPrefix(push.prefix ?? "kagent/");
    setExtra((push.protected ?? []).join(", "));
  }, [push.prefix, (push.protected ?? []).join(",")]);
  const put = (patch: PushSettings) => void save("workflows", { push: patch });
  const list = (text: string) => text.split(",").map((s) => s.trim()).filter(Boolean);
  return (
    <div className="wf-push" role="region" aria-label="Push">
      <GroupCard title="Push" description="A workflow with a push step sends each finished task's branch to the remote you name in it, only after you answer its card on the run's page. Never to a protected or the default branch, never over someone else's commits, never a merge or a tag.">
        <Toggle label="Workflows may push a task's branch (each push asks you)" checked={push.enabled === true} disabled={!settings || busy} onChange={(enabled) => put({ enabled })} />
        <Row label="Branch prefix" hint="The branches are named <prefix><run>/t<N> by KAgent.">
          <input aria-label="Branch prefix" value={prefix} disabled={!settings || busy} onChange={(e) => setPrefix(e.target.value)} onBlur={() => prefix !== (push.prefix ?? "kagent/") && put({ prefix })} />
        </Row>
        <Row label="More protected branches" hint={`Always protected: ${BUILT_IN.join(", ")}. Add yours, separated by commas; * stands for any text within one part of the name.`}>
          <input aria-label="More protected branches" value={extra} disabled={!settings || busy} placeholder="prod, hotfix/*" onChange={(e) => setExtra(e.target.value)} onBlur={() => list(extra).join(",") !== (push.protected ?? []).join(",") && put({ protected: list(extra) })} />
        </Row>
      </GroupCard>
    </div>
  );
}
