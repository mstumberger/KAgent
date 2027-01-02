// The side of the Map (flow-canvas.md section 12): the forms of Settings for the trigger or schedule that is drawn or selected.
import { useState } from "react";
import ScheduleCard from "../../settings/workflows/ScheduleCard";
import TriggerForm from "../../settings/workflows/TriggerForm";
import type { Row } from "../../settings/workflows/api";
import type { Trigger, TriggerBody, TriggerList } from "../../settings/workflows/triggersApi";
import { Toggle } from "../../settings/ui";

export type Panel =
  | { new: "trigger"; body: Partial<TriggerBody> }
  | { new: "schedule"; workflow: string }
  | { triggers: string[] }
  | { schedule: string };

interface Props {
  panel: Panel;
  rows: Row[];
  triggers: Trigger[];
  hashes: TriggerList["workflows"];
  mode: string;
  onClose: () => void;
  onCreated: (body: TriggerBody) => Promise<void>;
  onSaved: (before: Trigger, body: TriggerBody) => Promise<void>;
  onSwitch: (trigger: Trigger, on: boolean) => Promise<void>;
  onSchedule: (workflow: string) => void;
}

export default function MapPanel({ panel, rows, triggers, hashes, mode, onClose, onCreated, onSaved, onSwitch, onSchedule }: Props) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const run = async (what: () => Promise<void>) => {
    setBusy(true);
    setError("");
    try {
      await what();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const workflow = "new" in panel && panel.new === "schedule" ? panel.workflow : "schedule" in panel ? panel.schedule : "";
  const row = rows.find((r) => r.name === workflow);
  const picked = "triggers" in panel ? triggers.filter((t) => panel.triggers.includes(t.id)) : [];
  return (
    <aside className="fl-side fl-edit fl-mappanel" aria-label="Details">
      <div className="row fl-save">
        <button type="button" data-tool="close-panel" onClick={onClose}>
          Close
        </button>
      </div>
      {error && (
        <p className="sb-error" role="alert" data-error="map">
          {error}
        </p>
      )}
      {"new" in panel && panel.new === "trigger" && (
        <>
          <h3>New trigger</h3>
          <TriggerForm initial={panel.body} workflows={hashes} mode={mode} busy={busy} onSave={(body) => void run(() => onCreated(body))} onCancel={onClose} />
        </>
      )}
      {row && (
        <ScheduleCard key={`${row.name}:${row.schedule?.id ?? ""}:${row.schedule?.scheduleText ?? ""}:${row.schedule?.goal ?? ""}:${row.schedule?.enabled ?? ""}`} name={row.name} schedule={row.schedule} onChanged={() => onSchedule(row.name)} />
      )}
      {picked.map((t) => (
        <section key={t.id} data-trigger={t.name}>
          <h3>{t.name}</h3>
          <div className="row">
            <Toggle checked={t.enabled} disabled={busy || !!t.problem} label={t.enabled ? "On" : "Off"} title={`Switch ${t.name}`} onChange={(on) => void run(() => onSwitch(t, on))} />
          </div>
          <TriggerForm key={JSON.stringify([t.source, t.goal, t.workflow])} trigger={t} workflows={hashes} mode={mode} busy={busy} onSave={(body) => void run(() => onSaved(t, body))} onCancel={onClose} />
        </section>
      ))}
    </aside>
  );
}

