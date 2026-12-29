// Settings -> Voice -> Audio: where the microphone and the speaker are (voice-audio.md section 7). In the window, the browser's; in KAgent,
// the daemon's own through PipeWire, so no window is needed. The four keys are protected: only this card sets them.
import { api } from "../../api";
import { useStore } from "../../store";
import type { SectionProps } from "../registry";
import { GroupCard, Row, SectionPage, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import Select from "../Select";
import CardState from "../form/CardState";
import { useLoad } from "../useLoad";

interface Devices {
  mics: { name: string }[];
  speakers: { name: string }[];
}

const NONE: Devices = { mics: [], speakers: [] };

function AudioCard() {
  const voice = useStore().state?.settings?.voice;
  const { save } = useSettingPatch();
  const daemon = voice?.audio === "daemon";
  const load = useLoad(() => (daemon ? api.get<Devices>("/api/voice/devices") : Promise.resolve(NONE)), [daemon]);
  const devices = load.data ?? NONE;
  const pick = (key: "micDevice" | "speakerDevice", list: { name: string }[], label: string) => {
    const value = voice?.[key] ?? "";
    const names = [...new Set([...(value ? [value] : []), ...list.map((d) => d.name)])];
    return (
      <Row label={label} hint="A device of this machine; the default one is used when none is picked.">
        <Select aria-label={label} value={value} onChange={(e) => void save("voice", { [key]: e.target.value })}>
          <option value="">(default)</option>
          {names.map((n) => (
            <option key={n} value={n}>
              {n}
            </option>
          ))}
        </Select>
      </Row>
    );
  };
  return (
    <GroupCard title="Audio" description="Where the microphone and the speaker of a voice session are.">
      <Row label="Microphone and speaker" hint={daemon ? "KAgent records and plays by itself through PipeWire: a hidden window can close during a call." : "The window's page records and plays, as before."} stacked>
        <div className="row" role="radiogroup" aria-label="Audio">
          <button type="button" role="radio" aria-checked={!daemon} className={!daemon ? "primary" : ""} onClick={() => void save("voice", { audio: "page" })}>
            In the window (browser)
          </button>
          <button type="button" role="radio" aria-checked={daemon} className={daemon ? "primary" : ""} onClick={() => void save("voice", { audio: "daemon" })}>
            In KAgent (no window needed, not yet verified)
          </button>
        </div>
      </Row>
      {daemon && (
        <>
          <CardState load={load}>{null}</CardState>
          {pick("micDevice", devices.mics, "Microphone")}
          {pick("speakerDevice", devices.speakers, "Speaker")}
          <Row label="Echo cancellation" hint="PipeWire's echo cancel for the session, so you can cut in while KAgent speaks. Off: the microphone is silent while KAgent speaks (headphones recommended).">
            <Toggle label="Echo cancellation" checked={voice?.echoCancel ?? true} onChange={(v) => void save("voice", { echoCancel: v })} />
          </Row>
        </>
      )}
    </GroupCard>
  );
}

export default function VoiceAudioPage({ title, description }: SectionProps) {
  return (
    <SectionPage title={title} description={description}>
      <AudioCard />
    </SectionPage>
  );
}
