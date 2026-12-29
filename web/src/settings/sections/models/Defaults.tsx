// The defaults (models.md section 7.6) in two cards: "Text" (which chat model answers, steps in, does the short jobs, reads the screen
// and decides, each picked in the model chooser, chooser.md; then the temperature) and "Pictures, video and music". The effort is chosen
// per conversation in the composer (picker.md). The live model is chosen in the Voice section.
import type { FormEvent } from "react";
import type { ProviderView } from "../../../api";
import ChooserField from "../../../components/chooser/ChooserField";
import type { PickerModel } from "../../../picker";
import { withRoutes, type RouteListed } from "../../../routes";
import { useStore } from "../../../store";
import LinkRow from "../../parts/LinkRow";
import { Field, GroupCard, Row } from "../../ui";
import { useDraft } from "../../useDraft";
import { useSettingPatch } from "../../useSettingPatch";
import { unusableWhy } from "./present";

type Pick = { label: string; key: "chatModel" | "fallbackModel" | "fastModel" | "visionModel" | "imageModel" | "videoModel" | "musicModel" | "decisionModel"; none: string; hint: string };

const PICKS: Pick[] = [
  { label: "Default chat model", key: "chatModel", none: "(none)", hint: "Answers every conversation." },
  { label: "Fallback", key: "fallbackModel", none: "(none)", hint: "Used when the chat model is busy or out of quota." },
  { label: "Fast", key: "fastModel", none: "(none)", hint: "A smaller model for the short jobs: it names new sessions and summarizes long conversations." },
  { label: "Vision", key: "visionModel", none: "(auto: the first Gemini flash model)", hint: 'Reads the screen for "what does this say?"' },
  { label: "Decision model", key: "decisionModel", none: "(none)", hint: "Answers pick-one and yes-or-no questions for KAgent itself. It never chats." },
  { label: "Image model", key: "imageModel", none: "(none)", hint: "Makes pictures for create_image. A model that makes images: switch on Makes image in its dialog. Speech uses the voice providers (Settings -> Voice)." },
  { label: "Video model", key: "videoModel", none: "(none)", hint: "Makes short videos for create_video, as a job in the background. A model that makes video: switch on Makes video in its dialog. Each video costs money: the card shows the estimate first." },
  { label: "Music model", key: "musicModel", none: "(none)", hint: "Makes music for create_music, as a job in the background. A model that makes audio and is no speech or live voice model." },
];

const MEDIA: Pick["key"][] = ["imageModel", "videoModel", "musicModel"];

/** The jobs that take a model from their own list (media.md sections 1 and 9.4, decision.md section 5), no route; the word of a model that is not in it. */
const OWN_LIST: Partial<Record<Pick["key"], { list: "image" | "video" | "music" | "decision"; not: string }>> = {
  imageModel: { list: "image", not: "does not make images" },
  videoModel: { list: "video", not: "does not make video" },
  musicModel: { list: "music", not: "does not make music" },
  decisionModel: { list: "decision", not: "is not a decision model" },
};

export default function Defaults({ chat, image = [], video = [], music = [], decision = [], providers, routes = [] }: { chat: PickerModel[]; image?: PickerModel[]; video?: PickerModel[]; music?: PickerModel[]; decision?: PickerModel[]; providers: ProviderView[]; routes?: RouteListed[] }) {
  const lists = { image, video, music, decision };
  const settings = useStore().state?.settings;
  const { save } = useSettingPatch();
  const [temperature, setTemperature, temperatureDirty] = useDraft({ value: settings?.options?.temperature ?? null });

  const temperatureOk = temperature.value === null || (temperature.value >= 0 && temperature.value <= 2);
  const saveTemperature = (e: FormEvent) => {
    e.preventDefault();
    if (temperatureDirty && temperatureOk) void save("options", { temperature: temperature.value });
  };

  const row = ({ label, key, none, hint }: Pick) => {
    const current = settings?.[key] ?? "";
    // The vision job offers only models that read images (the daemon refuses the others).
    // A route of the job comes first (routes.md section 9): `vision` routes for the vision job, `chat` routes for the others.
    // The image job offers the models that make images (media.md section 1) and no route.
    // Video and music offer the models the daemon lists for them, read from the capabilities (media.md section 9.4).
    const own = OWN_LIST[key];
    const models = own ? lists[own.list] : withRoutes(key === "visionModel" ? chat.filter((m) => m.config.supportsImage) : chat, routes, key === "visionModel" ? "vision" : "chat");
    const judge = (ref: string) => (own && own.list !== "image" ? unusableWhy(ref, providers, null) ?? (models.some((m) => `${m.providerId}::${m.id}` === ref) ? null : own.not) : unusableWhy(ref, providers, key === "imageModel" ? "image" : "chat"));
    const why = current ? judge(current) : null;
    const keptHint = (ref: string) => judge(ref) ?? (key === "visionModel" ? "does not read images" : own ? own.not : "not in the list");
    return (
      <Row key={key} label={label} hint={hint}>
        <div className="dd-cell">
          <ChooserField ariaLabel={label} models={models} value={current} none={{ label: none }} keptHint={keptHint} onChange={(value) => void save(key, value)} />
          {why && <span className="ui-inline-bad">{why}</span>}
        </div>
      </Row>
    );
  };

  return (
    <>
      <GroupCard title="Text" description="Which model does which job. Only a model with the chat role can be chosen for the text jobs, and one that answers decisions for that one; one that cannot be used says why. A route (page Routes) can be chosen like a model.">
        {PICKS.filter((p) => !MEDIA.includes(p.key)).map(row)}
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
      <GroupCard title="Pictures, video and music" description="Only a model that makes images, video or music can be chosen for that job; one that cannot be used says why.">
        {PICKS.filter((p) => MEDIA.includes(p.key)).map(row)}
      </GroupCard>
      <LinkRow text="The live voice model is set in Voice." linkLabel="Open Voice" section="voice" />
    </>
  );
}
