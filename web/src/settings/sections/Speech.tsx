// Voice -> Speech: the card "Speech" (voice-providers.md section 8): the speech-to-text and text-to-speech providers with their links,
// keys, models and voices, a Test row each, and the engine switch (live voice or pipeline voice).
import { useStore } from "../../store";
import type { SectionProps } from "../registry";
import { GroupCard, Row, SectionPage } from "../ui";
import CardState from "../form/CardState";
import { useLoad } from "../useLoad";
import { useSettingPatch } from "../useSettingPatch";
import KindBlock from "../speech/KindBlock";
import { speechApi } from "../speech/api";
import "../speech/speech.css";

const PRIVACY = "With a hosted provider, what you say goes to that provider. A local server keeps it on your machine or your network. Gemini Live is unchanged.";
const ENGINES = [
  { id: "live", label: "Live voice", hint: "One model listens, thinks and speaks: the fastest." },
  { id: "pipeline", label: "Pipeline voice", hint: "Speech to text, then the Brain, then text to speech, from the providers below. Slower (about 1 to 3 s to the first sound with a fast Brain); what is mis-heard comes from the speech-to-text provider; it works offline with local parts and a local Brain." },
] as const;

function SpeechCard() {
  const settings = useStore().state?.settings;
  const { save } = useSettingPatch();
  // The settings change (a pick, an address): read the providers again so `missing` and the forms follow.
  const load = useLoad(() => speechApi.get(), [settings?.voice]);
  const { data: view, reload } = load;
  const engine = settings?.voice?.engine ?? "live";
  return (
    <GroupCard title="Speech" description="Providers that turn speech into text and text into speech. Used by pipeline voice and by Telegram voice notes.">
      <p className="hint ui-note">{PRIVACY}</p>
      <Row label="Voice engine" hint={ENGINES.find((e) => e.id === engine)?.hint} stacked>
        <div className="row" role="radiogroup" aria-label="Voice engine">
          {ENGINES.map((e) => (
            <button key={e.id} type="button" role="radio" aria-checked={e.id === engine} className={e.id === engine ? "primary" : ""} onClick={() => void save("voice", { engine: e.id })}>
              {e.label}
            </button>
          ))}
        </div>
      </Row>
      {engine === "pipeline" && view && (view.stt.missing || view.tts.missing) && (
        <p className="hint ui-note warn-text" role="alert">
          {[view.stt.missing, view.tts.missing].filter(Boolean).join(" ")} The next voice session will not start until both are set.
        </p>
      )}
      <CardState load={load}>{null}</CardState>
      {view && (
        <>
          <KindBlock kind="stt" providers={view.providers} pick={view.stt} usage={view.usage} elevenlabs={view.elevenlabs} reload={reload} />
          <KindBlock kind="tts" providers={view.providers} pick={view.tts} usage={view.usage} elevenlabs={view.elevenlabs} reload={reload} />
        </>
      )}
    </GroupCard>
  );
}

export default function SpeechPage({ title, description }: SectionProps) {
  return (
    <SectionPage title={title} description={description}>
      <SpeechCard />
    </SectionPage>
  );
}
