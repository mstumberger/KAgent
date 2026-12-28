// The Evidence card of Settings -> Time tracker (time-tracker.md section 11.5): one switch per source of evidence, its state (never hidden
// when it is off, "not available" is never shown as zero), the last run, and "Collect today". Reading happens in the daemon, read-only.
import { useEffect, useState } from "react";
import { events } from "../../events";
import { notify } from "../../components/toasts";
import { useStore } from "../../store";
import { collectEvidence, readEvidence, type EvidenceCollector } from "../../tracker";
import CardState from "../form/CardState";
import { GroupCard, Row, Toggle } from "../ui";
import { useLoad } from "../useLoad";
import { useSettingPatch } from "../useSettingPatch";

const LABEL: Record<EvidenceCollector["name"], string> = {
  git: "Git commits",
  shell: "Shell history",
  ide: "IDE projects",
  browser: "Browser history",
  agents: "Agent sessions",
  huddles: "Slack huddles",
  gh: "GitHub (gh)",
  microphone: "Calls (microphone)",
};

function state(c: EvidenceCollector): string {
  if (!c.on) return "Off";
  if (c.status === "notAvailable") return `Not available: ${c.note}`;
  if (c.status === "error") return `Failed: ${c.note}`;
  if (c.status === "notRun") return "On, not collected yet";
  const when = c.at ? ` at ${new Date(c.at * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false })}` : "";
  return `${c.count ?? 0} found${c.truncated ? " (cut at the limit)" : ""}${when}${c.note && !c.truncated ? `, ${c.note}` : ""}`;
}

export default function Evidence() {
  const cfg = useStore().state?.settings?.tracker?.evidence ?? {};
  const enabled = useStore().state?.settings?.tracker?.enabled ?? false;
  const { save } = useSettingPatch();
  const [again, setAgain] = useState(0);
  const load = useLoad(() => readEvidence(), [again]);
  const day = load.data;
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    return events.on((ev) => {
      if (ev.type === "trackerChanged") setAgain((n) => n + 1);
    });
  }, []);
  const collect = () => {
    setBusy(true);
    collectEvidence().then(
      () => {
        setBusy(false);
        load.reload();
      },
      (e) => {
        setBusy(false);
        notify(`Collect failed: ${e instanceof Error ? e.message : String(e)}`);
      },
    );
  };
  const rows = day?.collectors ?? [];
  const items = day ? day.blocks.reduce((n, b) => n + b.items.length, day.unplaced.length) : 0;
  return (
    <GroupCard title="Evidence" description="After the fact, read what other tools on this machine kept about the day and attach it to your blocks. Read-only, off until you switch a source on. Secrets are removed before anything is stored.">
      <CardState load={load}>
        {rows.map((c) => (
          <Row key={c.name} label={LABEL[c.name]} hint={c.reads}>
            <div className="trk-status" data-testid={`evidence-${c.name}`} data-status={c.status}>
              <Toggle title={`Evidence: ${LABEL[c.name]}`} checked={(cfg as Record<string, boolean | undefined>)[c.name] ?? false} onChange={(v) => void save("tracker", { evidence: { [c.name]: v } }).then(load.reload)} />
              <span className="hint" data-testid={`evidence-state-${c.name}`}>
                {state(c)}
              </span>
            </div>
          </Row>
        ))}
      </CardState>
      <div className="row">
        <button className="primary" disabled={busy || !enabled} onClick={collect} title={enabled ? undefined : "Switch the tracker on first"}>
          {busy ? "Collecting..." : "Collect today"}
        </button>
        <span className="hint" data-testid="evidence-total">
          {day ? `${items} item(s) kept for ${day.date}` : ""}
        </span>
      </div>
    </GroupCard>
  );
}
