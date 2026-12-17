// The owner's rules for subagents (agents.md section 2a): the cheaper model they work on, and the minutes after which a silent
// subagent is told to its conversation. Saved under `settings.agents`, which only the screen changes.
import { useState, type FormEvent } from "react";
import ChooserField from "../../components/chooser/ChooserField";
import type { PickerModel } from "../../picker";
import { Field, GroupCard } from "../ui";
import { useDraft } from "../useDraft";

export interface AgentsSettings {
  workerModel?: string;
  silentMinutes?: number;
}

interface Props {
  section: AgentsSettings | undefined;
  /** Chat models; routes are left out (a worker model is one model). */
  models: PickerModel[];
  busy: boolean;
  disabled: boolean;
  save: (patch: AgentsSettings) => Promise<unknown>;
}

export default function WorkerCard({ section, models, busy, disabled, save }: Props) {
  const saved = section?.workerModel ?? "";
  const [model, setModel] = useState<string | null>(null);
  const shown = model ?? saved;
  const [minutes, setMinutes, minutesDirty] = useDraft(String(section?.silentMinutes ?? 10));
  const minutesOk = Number.isInteger(Number(minutes)) && Number(minutes) >= 1 && Number(minutes) <= 120;
  const plain = models.filter((m) => !m.ref.startsWith("route::"));

  const pick = (next: string) => {
    setModel(next);
    void save({ workerModel: next }).then(() => {
      setModel(null);
    });
  };
  const saveMinutes = (e: FormEvent) => {
    e.preventDefault();
    if (minutesDirty && minutesOk) void save({ silentMinutes: Number(minutes) });
  };

  return (
    <GroupCard title="Worker model" description="The conversation's model plans and briefs; subagents do the work on this cheaper model. A job marked strong (security, a migration, a protocol) runs on the conversation's model.">
      <div className="ui-field">
        <span className="ui-field-label">Subagents run on</span>
        <ChooserField ariaLabel="Worker model" models={plain} value={shown} none={{ label: "The conversation's model" }} keptHint={() => "the providers no longer list it"} disabled={disabled || busy} onChange={pick} />
        <span className="hint" data-testid="worker-empty-line">
          {shown ? "A profile's model, or a model the call names, still wins." : "Empty: a subagent runs on the model of its conversation."}
        </span>
      </div>
      <form className="ui-form sb-max" onSubmit={saveMinutes}>
        <Field label="Report a silent subagent after" hint="Minutes without a model request or a tool call, 1 to 120. The conversation is told once; the subagent is not stopped.">
          <input type="number" min={1} max={120} step={1} aria-label="Silent minutes" value={minutes} disabled={disabled} onChange={(e) => setMinutes(e.target.value)} />
        </Field>
        <div className="row">
          <button className="primary" type="submit" disabled={!minutesDirty || !minutesOk || busy || disabled}>
            Save
          </button>
          {minutesDirty && !minutesOk && <span className="ui-inline-bad">A whole number from 1 to 120.</span>}
        </div>
      </form>
    </GroupCard>
  );
}
