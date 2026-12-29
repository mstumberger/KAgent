// Settings -> Workflows -> Publishing, Pull requests (pr-readiness.md section 3): the switch for watching a pushed run's pull request with the
// owner's own gh login, read only, off by default; how long a watch lasts; whether gh is usable; the calls used this hour.
import { useEffect, useState } from "react";
import { useStore } from "../../store";
import { GroupCard, Row, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { readinessApi, type Overview } from "../../views/runs/readinessApi";

interface PrReadiness {
  enabled?: boolean;
  maxDays?: number;
}

const ghWords = (o: Overview | null): string => {
  if (!o) return "not read yet";
  if (o.ghStatus.state === "found") return `found at ${o.ghStatus.path ?? ""}`;
  if (o.ghStatus.state === "refused") return `not used: ${o.ghStatus.why ?? "refused"}`;
  return "not installed";
};

export default function ReadinessCard() {
  const settings = useStore().state?.settings;
  const { save, busy } = useSettingPatch();
  const cur = ((settings?.workflows as { prReadiness?: PrReadiness } | undefined)?.prReadiness ?? {}) as PrReadiness;
  const [days, setDays] = useState(String(cur.maxDays ?? 7));
  const [ov, setOv] = useState<Overview | null>(null);
  useEffect(() => {
    setDays(String(cur.maxDays ?? 7));
  }, [cur.maxDays]);
  useEffect(() => {
    let open = true;
    readinessApi.overview().then(
      (o) => {
        if (open) setOv(o);
      },
      () => {},
    );
    return () => {
      open = false;
    };
  }, [cur.enabled]);
  const put = (patch: PrReadiness) => void save("workflows", { prReadiness: patch });
  const n = Number(days);
  return (
    <div className="wf-push wf-readiness" role="region" aria-label="Pull requests">
      <GroupCard title="Pull requests" description="After a run pushed a task's branch and you opened its pull request, KAgent can read its state with your own gh login and tell you once when it is ready or what is in the way. It never merges, comments, approves or reruns a check. You start each watch on the run's page.">
        <Toggle label="Watch a run's pull request with your gh login, read only (KAgent never merges)" checked={cur.enabled === true} disabled={!settings || busy} onChange={(enabled) => put({ enabled })} />
        <Row label="Days a watch lasts" hint="1 to 30. A watch ends by itself after this long.">
          <input type="number" min={1} max={30} aria-label="Days a watch lasts" value={days} disabled={!settings || busy} onChange={(e) => setDays(e.target.value)} onBlur={() => Number.isInteger(n) && n >= 1 && n <= 30 && n !== (cur.maxDays ?? 7) && put({ maxDays: n })} />
        </Row>
        <div className="hint" data-readiness-gh>gh: {ghWords(ov)}</div>
        <div className="hint" data-readiness-calls>Calls to GitHub this hour: {ov ? `${ov.calls.used} of ${ov.calls.cap}` : "not read yet"}</div>
      </GroupCard>
    </div>
  );
}
