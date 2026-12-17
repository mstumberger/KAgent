// The self queue (factory.md section 10): on the weekend KAgent reviews its week's sessions and plans the accepted self tickets through
// the desk. OFF until you turn it on: it spends your Claude Code subscription while you are away. Nothing is built before you say so.
// Every setting here is yours only (the agent's settings tool cannot change it).
import { useEffect, useState } from "react";
import { api } from "../../api";
import { useStore } from "../../store";
import Select from "../Select";
import { Field, GroupCard, Row, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";

interface SelfSettings {
  enabled: boolean;
  day: "saturday" | "sunday";
  at: string;
  plansPerWeekend: number;
  buildsPerDay: number;
}

interface SelfView {
  nextRun: string | null;
  lastWeekend: string | null;
  lastResult: string;
  buildsToday: number;
  building: { key: string; run: string } | null;
  held: string | null;
}

const DEFAULTS: SelfSettings = { enabled: false, day: "saturday", at: "08:00", plansPerWeekend: 10, buildsPerDay: 3 };

function when(iso: string | null): string {
  if (!iso) return "";
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? iso : d.toLocaleString([], { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
}

export default function SelfQueueCard() {
  const { save, busy } = useSettingPatch();
  const settings = useStore().state?.settings;
  const cfg = { ...DEFAULTS, ...((settings?.selfQueue as Partial<SelfSettings> | undefined) ?? {}) };
  const [view, setView] = useState<SelfView | null>(null);
  const [typed, setTyped] = useState<{ base: string; at: string; plans: string; builds: string } | null>(null);
  const base = `${cfg.at}|${cfg.plansPerWeekend}|${cfg.buildsPerDay}`;
  const form = typed && typed.base === base ? typed : { base, at: cfg.at, plans: String(cfg.plansPerWeekend), builds: String(cfg.buildsPerDay) };
  const plans = Number(form.plans);
  const builds = Number(form.builds);
  const atOk = /^([01]\d|2[0-3]):[0-5]\d$/.test(form.at);
  const valid = atOk && Number.isInteger(plans) && plans >= 1 && plans <= 10 && Number.isInteger(builds) && builds >= 1 && builds <= 10;
  const dirty = form.at !== cfg.at || plans !== cfg.plansPerWeekend || builds !== cfg.buildsPerDay;
  useEffect(() => {
    let live = true;
    api.get<SelfView>("/api/self-queue").then(
      (v) => {
        if (live) setView(v);
      },
      () => {
        if (live) setView(null);
      },
    );
    return () => {
      live = false;
    };
  }, [base, cfg.enabled, cfg.day]);
  const edit = (patch: Partial<typeof form>) => setTyped({ ...form, ...patch });
  return (
    <GroupCard
      title="Self queue"
      description="On the weekend KAgent reviews its week's sessions and writes a plan for each accepted self ticket (Claude Code in plan mode). You read each plan on its ticket: Go, Ask for changes or Drop, and who builds it. One message tells you when the plans are ready."
    >
      <p className="sq-warn" role="note">
        Off until you turn it on: on the weekend it spends your Claude Code subscription while you are away (the session review and one plan run per ticket). Nothing is built before you say so.
      </p>
      <Row label="Plan on the weekend" hint="A slot missed while the computer was off or asleep runs once at the next start that weekend, never twice.">
        <Toggle checked={cfg.enabled} label="Self queue" disabled={!settings || busy} onChange={(on) => void save("selfQueue", { enabled: on })} />
      </Row>
      <Row label="Day" hint="The weekend's slot.">
        <Select aria-label="Day of the self queue" value={cfg.day} disabled={!settings || busy} onChange={(e) => void save("selfQueue", { day: e.target.value })}>
          <option value="saturday">Saturday</option>
          <option value="sunday">Sunday</option>
        </Select>
      </Row>
      <form
        className="ui-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (valid) void save("selfQueue", { at: form.at, plansPerWeekend: plans, buildsPerDay: builds }).then(() => setTyped(null));
        }}
      >
        <Field label="Hour" hint="HH:MM, local time. The default is 08:00.">
          <input type="text" inputMode="numeric" aria-label="Hour of the self queue" value={form.at} disabled={!settings} onChange={(e) => edit({ at: e.target.value })} />
        </Field>
        <Field label="Plans per weekend" hint="1 to 10. The default is 10; the desk's plan runs a day hold too.">
          <input type="number" min={1} max={10} step={1} aria-label="Plans per weekend" value={form.plans} disabled={!settings} onChange={(e) => edit({ plans: e.target.value })} />
        </Field>
        <Field label="Self builds a day" hint="1 to 10. The default is 3, one at a time. Counted over restarts. A build starts only on your Go.">
          <input type="number" min={1} max={10} step={1} aria-label="Self builds a day" value={form.builds} disabled={!settings} onChange={(e) => edit({ builds: e.target.value })} />
        </Field>
        <div className="row">
          <button className="primary" type="submit" disabled={!valid || busy || !settings || !dirty}>
            Save
          </button>
          {dirty && !valid && <span className="ui-inline-bad">The hour is HH:MM; the caps are whole numbers from 1 to 10.</span>}
        </div>
      </form>
      {view && (
        <dl className="sq-facts" aria-label="Self queue state">
          <dt>Next run</dt>
          <dd>{cfg.enabled && view.nextRun ? when(view.nextRun) : "off"}</dd>
          <dt>Last result</dt>
          <dd>{view.lastResult ? `${view.lastWeekend ? `${view.lastWeekend}: ` : ""}${view.lastResult}` : "never ran"}</dd>
          <dt>Self builds today</dt>
          <dd>
            {view.buildsToday} of {cfg.buildsPerDay}
            {view.building ? `; ${view.building.key} is being built (run ${view.building.run})` : ""}
          </dd>
          {view.held && (
            <>
              <dt>Held</dt>
              <dd>{view.held}</dd>
            </>
          )}
        </dl>
      )}
    </GroupCard>
  );
}
