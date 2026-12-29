// The desk (factory.md section 5.2): whether a ready ticket is planned by Claude Code at once, and how many plan runs a day. Every
// plan run uses your subscription; both settings are yours only (the agent's settings tool cannot change them).
import { useState } from "react";
import { useStore } from "../../store";
import { Field, GroupCard, Row, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { CODER_MODELS } from "./models";
import DeskQueue from "./DeskQueue";

interface DeskSettings {
  autoPlan: boolean;
  plansPerDay: number;
  planModel: string;
  buildModel: string;
  securityBuildModel: string;
}

const MODELS = [
  { key: "planModel", label: "Model for plans", hint: "What plan runs ask for. Fable may be billed as usage credits: check /model in Claude Code." },
  { key: "buildModel", label: "Model for builds", hint: "The implementer of a build by Claude Code alone. auto: the model the plan recommends. A team build uses its members'." },
  { key: "securityBuildModel", label: "Model for security builds", hint: "For a ticket marked security: never less than opus." },
] as const;

export default function DeskCard() {
  const { save, busy } = useSettingPatch();
  const settings = useStore().state?.settings;
  const desk = settings?.desk as DeskSettings | undefined;
  const [typed, setTyped] = useState<{ base: number; text: string } | null>(null);
  const cap = desk?.plansPerDay ?? 10;
  const text = typed && typed.base === cap ? typed.text : String(cap);
  const n = Number(text);
  const valid = Number.isInteger(n) && n >= 1 && n <= 100;
  const [models, setModels] = useState<Partial<Pick<DeskSettings, (typeof MODELS)[number]["key"]>>>({});
  const changed = MODELS.some((m) => models[m.key] !== undefined && models[m.key] !== desk?.[m.key]);
  return (
    <GroupCard title="Ticket plans" description="A ticket that is ready (a project, what done means) is planned by Claude Code in plan mode: it reads the project and writes the plan on the ticket. You read it and click Go. Each plan run uses your subscription.">
      <Row label="Plan a ready ticket at once" hint="Off: a ready ticket waits for its Plan button. Tickets you make by voice follow this too.">
        <Toggle checked={desk?.autoPlan ?? true} label="Plan at once" disabled={!settings || busy} onChange={(on) => void save("desk", { autoPlan: on })} />
      </Row>
      <form
        className="ui-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (valid) void save("desk", { plansPerDay: n }).then(() => setTyped(null));
        }}
      >
        <Field label="Plan runs a day" hint="1 to 100. The default is 10. Counted over restarts; at the cap a ticket waits for tomorrow or your Plan button.">
          <input type="number" min={1} max={100} step={1} aria-label="Plan runs a day" value={text} disabled={!settings} onChange={(e) => setTyped({ base: cap, text: e.target.value })} />
        </Field>
        <div className="row">
          <button className="primary" type="submit" disabled={!valid || busy || !settings || n === cap}>
            Save
          </button>
        </div>
      </form>
      <form
        className="ui-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (changed) void save("desk", models).then(() => setModels({}));
        }}
      >
        <datalist id="desk-models">
          <option value="auto" />
          {CODER_MODELS.map((m) => (
            <option key={m} value={m} />
          ))}
        </datalist>
        {MODELS.map((m) => (
          <Field key={m.key} label={m.label} hint={m.hint}>
            <input list="desk-models" aria-label={m.label} value={models[m.key] ?? desk?.[m.key] ?? ""} placeholder="the profile's model" disabled={!settings} onChange={(e) => setModels({ ...models, [m.key]: e.target.value.trim() })} />
          </Field>
        ))}
        <div className="row">
          <button className="primary" type="submit" disabled={!changed || busy || !settings} aria-label="Save the models">
            Save
          </button>
        </div>
      </form>
      <DeskQueue />
    </GroupCard>
  );
}
