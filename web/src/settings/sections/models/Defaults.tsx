// Defaults (models.md section 7.6): which chat model answers, steps in, does the
// short jobs and reads the screen (each is picked in the model chooser, chooser.md); then the temperature. The effort is chosen per
// conversation in the composer (picker.md). The
// live model is chosen in the Voice section.
import type { FormEvent } from "react";
import type { ProviderView } from "../../../api";
import ChooserField from "../../../components/chooser/ChooserField";
import type { PickerModel } from "../../../picker";
import { withRoutes, type RouteListed } from "../../../routes";
import { useStore } from "../../../store";
import { Field, GroupCard, Row } from "../../ui";
import { useDraft } from "../../useDraft";
import { useSettingPatch } from "../../useSettingPatch";
import { unusableWhy } from "./present";

type Pick = { label: string; key: "chatModel" | "fallbackModel" | "fastModel" | "visionModel" | "imageModel"; none: string; hint: string };

const PICKS: Pick[] = [
  { label: "Default chat model", key: "chatModel", none: "(none)", hint: "Answers every conversation." },
  { label: "Fallback", key: "fallbackModel", none: "(none)", hint: "Used when the chat model is busy or out of quota." },
  { label: "Fast", key: "fastModel", none: "(none)", hint: "A smaller model for the short jobs: it names new sessions and summarizes long conversations." },
  { label: "Vision", key: "visionModel", none: "(auto: the first Gemini flash model)", hint: 'Reads the screen for "what does this say?"' },
  { label: "Image model", key: "imageModel", none: "(none)", hint: "Makes pictures for create_image. A model that makes images: switch on Makes image in its dialog. Speech uses the voice providers (Settings -> Voice)." },
];

export default function Defaults({ chat, image = [], providers, routes = [] }: { chat: PickerModel[]; image?: PickerModel[]; providers: ProviderView[]; routes?: RouteListed[] }) {
  const settings = useStore().state?.settings;
  const { save } = useSettingPatch();
  const [temperature, setTemperature, temperatureDirty] = useDraft({ value: settings?.options?.temperature ?? null });

  const temperatureOk = temperature.value === null || (temperature.value >= 0 && temperature.value <= 2);
  const saveTemperature = (e: FormEvent) => {
    e.preventDefault();
    if (temperatureDirty && temperatureOk) void save("options", { temperature: temperature.value });
  };

  return (
    <GroupCard title="Defaults" description="Which model does which job. Only a model with the chat role can be chosen for the text jobs, and one that makes images for the Image model; one that cannot be used says why. A route (below) can be chosen like a model.">
      {PICKS.map(({ label, key, none, hint }) => {
        const current = settings?.[key] ?? "";
        // The vision job offers only models that read images (the daemon refuses the others).
        // A route of the job comes first (routes.md section 9): `vision` routes for the vision job, `chat` routes for the others.
        // The image job offers the models that make images (media.md section 1) and no route.
        const models = key === "imageModel" ? image : withRoutes(key === "visionModel" ? chat.filter((m) => m.config.supportsImage) : chat, routes, key === "visionModel" ? "vision" : "chat");
        const why = current ? unusableWhy(current, providers, key === "imageModel" ? "image" : "chat") : null;
        const keptHint = (ref: string) => unusableWhy(ref, providers, key === "imageModel" ? "image" : "chat") ?? (key === "visionModel" ? "does not read images" : key === "imageModel" ? "does not make images" : "not in the list");
        return (
          <Row key={key} label={label} hint={hint}>
            <div className="dd-cell">
              <ChooserField ariaLabel={label} models={models} value={current} none={{ label: none }} keptHint={keptHint} onChange={(value) => void save(key, value)} />
              {why && <span className="ui-inline-bad">{why}</span>}
            </div>
          </Row>
        );
      })}
      <form className="ui-form" onSubmit={saveTemperature}>
        <Field label="Temperature" hint="0 to 2. Lower is more exact, higher more varied. Empty: what the provider chooses.">
          <input type="number" min={0} max={2} step={0.1} value={temperature.value ?? ""} onChange={(e) => setTemperature({ value: e.target.value.trim() === "" ? null : Number(e.target.value) })} />
        </Field>
        <div className="row">
          <button className="primary" type="submit" disabled={!temperatureDirty || !temperatureOk}>
            Save temperature
          </button>
          {!temperatureOk && temperatureDirty && <span className="ui-inline-bad">Temperature: 0 to 2.</span>}
        </div>
      </form>
    </GroupCard>
  );
}
