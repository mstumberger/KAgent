// One kind of speech (voice-providers.md section 8): the providers of the catalog, the form of the picked one and its Test row.
import { useEffect, useState } from "react";
import { recordPcm16, playPcm16 } from "../../voice/testAudio";
import Select from "../Select";
import { Badge, Row } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import LocalEngine from "./LocalEngine";
import { isEngine, modelsOf, speechApi, type SpeechKind, type SpeechPick, type SpeechUsage, type VoiceProvider, type VoiceProviders } from "./api";

const KINDS = {
  stt: { title: "Speech to text", noun: "speech-to-text", provider: "sttProvider", model: "sttModel", url: "sttUrl" },
  tts: { title: "Text to speech", noun: "text-to-speech", provider: "ttsProvider", model: "ttsModel", url: "ttsUrl" },
} as const;

/** A text field that is saved when it is left or Enter is pressed. */
function Typed({ label, value, placeholder, onSave }: { label: string; value: string; placeholder?: string; onSave: (v: string) => void }) {
  // The caller keys the field by its saved value, so a saved change starts it afresh.
  const [text, setText] = useState(value);
  const commit = () => {
    if (text.trim() !== value) onSave(text.trim());
  };
  return (
    <input
      aria-label={label}
      value={text}
      placeholder={placeholder}
      onChange={(e) => setText(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") commit();
      }}
    />
  );
}

function KeyForm({ p, reload }: { p: VoiceProvider; reload: () => void }) {
  const [key, setKey] = useState("");
  const [error, setError] = useState("");
  const { report } = useSettingPatch();
  const save = async () => {
    setError("");
    try {
      await speechApi.putKey(p.id, key);
      setKey("");
      reload();
      report(`${p.name}: key stored`);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };
  const remove = async () => {
    await speechApi.deleteKey(p.id).catch(() => undefined);
    reload();
  };
  return (
    <Row label="API key" hint={p.keyOptional ? "Optional: only if the server asks for one. It is kept in the keyring and never shown again." : "Kept in the keyring and never shown again."}>
      {p.hasKey ? (
        <>
          <Badge tone="ok">Key stored</Badge>
          <button onClick={() => void remove()}>Remove</button>
        </>
      ) : (
        <>
          <input type="password" aria-label={`${p.name} API key`} autoComplete="off" value={key} placeholder="paste the key" onChange={(e) => setKey(e.target.value)} />
          <button disabled={!key.trim()} onClick={() => void save()}>
            Save key
          </button>
        </>
      )}
      {error && <span className="ui-inline-bad">{error}</span>}
    </Row>
  );
}

/** The Test row: speech to text records 3 seconds and shows what was heard; text to speech plays a fixed sentence. */
function TestRow({ kind, missing, reload }: { kind: SpeechKind; missing: string; reload: () => void }) {
  const [busy, setBusy] = useState("");
  const [result, setResult] = useState("");
  const [failed, setFailed] = useState(false);
  const run = async () => {
    setFailed(false);
    setResult("");
    try {
      if (kind === "stt") {
        setBusy("Recording");
        const rec = await recordPcm16(3, (left) => setBusy(`Speak now: ${left}`));
        setBusy("Transcribing");
        const t = await speechApi.testStt(rec.audio, rec.rate);
        setResult(t.text.trim() ? `Heard (${t.language ?? "language unknown"}, ${(t.tookMs / 1000).toFixed(1)} s): ${t.text}${t.lowConfidence ? " (low confidence)" : ""}` : `Heard nothing (${(t.tookMs / 1000).toFixed(1)} s).`);
      } else {
        setBusy("Asking");
        const t = await speechApi.testTts();
        setResult(`Playing "${t.sentence}": the audio came in ${(t.tookMs / 1000).toFixed(1)} s.`);
        setBusy("Playing");
        await playPcm16(t.audio, t.rate);
      }
    } catch (e) {
      setFailed(true);
      setResult(e instanceof DOMException ? "The microphone is not available (permission denied?)." : e instanceof Error ? e.message : String(e));
    } finally {
      setBusy("");
      reload();
    }
  };
  return (
    <div className="sp-test">
      <button disabled={!!busy || !!missing} title={missing || "One request to the provider"} onClick={() => void run()}>
        {busy || (kind === "stt" ? "Test: record 3 seconds" : "Test: say a sentence")}
      </button>
      <span className="hint">Makes one request to the provider.</span>
      {result && (
        <p className={`sp-result${failed ? " sp-bad" : ""}`} role={failed ? "alert" : "status"}>
          {result}
        </p>
      )}
    </div>
  );
}

export default function KindBlock({ kind, providers, pick, usage, elevenlabs, reload }: { kind: SpeechKind; providers: VoiceProvider[]; pick: SpeechPick; usage: SpeechUsage[]; elevenlabs?: VoiceProviders["elevenlabs"]; reload: () => void }) {
  const { save } = useSettingPatch();
  const k = KINDS[kind];
  const list = providers.filter((p) => p.kinds.includes(kind));
  const picked = list.find((p) => p.id === pick.provider);
  const set = (field: string, value: string) => void save("voice", { [field]: value });
  const used = usage.find((u) => u.id === pick.provider);
  // The last provider that was picked (not "None"): coming back to it through None keeps its model and voice.
  const [last, setLast] = useState(pick.provider);
  useEffect(() => {
    if (pick.provider) setLast(pick.provider);
  }, [pick.provider]);
  // Another provider starts from its own defaults: a model or a voice of the last one means nothing to it (an OpenAI voice is no ElevenLabs id).
  const switchTo = (id: string) => {
    if (id === pick.provider) return;
    const other = !!last && id !== last;
    void save("voice", other ? { [k.provider]: id, [k.model]: "", ...(kind === "tts" ? { ttsVoice: "" } : {}) } : { [k.provider]: id });
  };
  return (
    <section className="sp-block" aria-label={k.title}>
      <h4>{k.title}</h4>
      <div className="sp-list" role="radiogroup" aria-label={`${k.title} provider`}>
        <div className={`sp-provider${picked ? "" : " picked"}`}>
          <div className="sp-head">
            <button type="button" role="radio" aria-checked={!picked} onClick={() => set(k.provider, "")}>
              None
            </button>
            <span className="hint">{kind === "stt" ? "Pipeline voice and voice notes need one." : "Pipeline voice and spoken replies need one."}</span>
          </div>
        </div>
        {list.map((p) => (
          <div key={p.id} className={`sp-provider${p.id === pick.provider ? " picked" : ""}`} data-provider={p.id}>
            <div className="sp-head">
              <button type="button" role="radio" aria-checked={p.id === pick.provider} onClick={() => switchTo(p.id)}>
                {p.name}
              </button>
              {p.local && <Badge tone="accent">Local</Badge>}
              <Badge tone={p.free ? "ok" : "neutral"}>{p.free ? "Free" : "Paid"}</Badge>
              <Badge tone="neutral">{`Slovenian: ${p.slovenian}`}</Badge>
            </div>
            <span className="hint">{p.freeNote}</span>
            {p.note && <span className="hint">{p.note}</span>}
            <div className="sp-links">
              {p.pricingUrl && (
                <a href={p.pricingUrl} target="_blank" rel="noreferrer">
                  Pricing
                </a>
              )}
              <a href={p.keyUrl} target="_blank" rel="noreferrer">
                {isEngine(p) ? "Project page" : p.local ? "Example server" : "Get a key"}
              </a>
            </div>
            {p.id === pick.provider && isEngine(p) && (
              <div className="sp-form">
                <LocalEngine p={p} kind={kind} pick={pick} reload={reload} />
                {used && <span className="hint">{`${used.today} requests today, ${used.month} this month (counted by KAgent).`}</span>}
              </div>
            )}
            {p.id === pick.provider && !isEngine(p) && (
              <div className="sp-form">
                {p.base === null && (
                  <Row label="Address" hint="The server's base address, for example http://127.0.0.1:8000/v1. Nothing leaves your machine or your network.">
                    <Typed key={pick.url} label={`${k.title} address`} value={pick.url} placeholder="http://127.0.0.1:8000/v1" onSave={(v) => set(k.url, v)} />
                  </Row>
                )}
                {(!p.local || p.hasKey || p.keyOptional) && <KeyForm p={p} reload={reload} />}
                <Row label="Model" hint={p.local ? "As the server names it; empty is the first suggestion." : undefined}>
                  {p.local ? (
                    <Typed key={pick.model} label={`${k.title} model`} value={pick.model} placeholder={modelsOf(p, kind)[0]} onSave={(v) => set(k.model, v)} />
                  ) : (
                    <Select aria-label={`${k.title} model`} value={pick.model || modelsOf(p, kind)[0]} onChange={(e) => set(k.model, e.target.value)}>
                      {modelsOf(p, kind).map((m) => (
                        <option key={m}>{m}</option>
                      ))}
                    </Select>
                  )}
                </Row>
                {p.api === "elevenlabs" && elevenlabs && (
                  <Row label="Region" hint="The ElevenLabs host your account uses; only the hosts of its documentation can be picked.">
                    <Select aria-label={`${k.title} ElevenLabs region`} value={elevenlabs.region} onChange={(e) => set("elevenlabsRegion", e.target.value)}>
                      {elevenlabs.regions.map((r) => (
                        <option key={r.id} value={r.id}>
                          {r.id ? `${r.id.toUpperCase()}: ${r.host}` : `Default: ${r.host}`}
                        </option>
                      ))}
                    </Select>
                  </Row>
                )}
                {kind === "tts" && !p.local && !p.voiceTyped && p.voices.length === 0 && <span className="hint">The voice is part of the model.</span>}
                {kind === "tts" && (p.local || p.voiceTyped || p.voices.length > 0) && (
                  <Row label="Voice" hint={p.voiceTyped ? "The voice id from your voice library at the provider (letters, digits, _ and -)." : undefined}>
                    {p.voiceTyped ? (
                      <Typed key={pick.voice ?? ""} label="Voice" value={pick.voice ?? ""} placeholder="voice id" onSave={(v) => set("ttsVoice", v)} />
                    ) : p.local ? (
                      <Typed key={pick.voice ?? ""} label="Voice" value={pick.voice ?? ""} placeholder={p.voices[0]} onSave={(v) => set("ttsVoice", v)} />
                    ) : (
                      <Select aria-label="Voice" value={pick.voice || p.voices[0]} onChange={(e) => set("ttsVoice", e.target.value)}>
                        {p.voices.map((v) => (
                          <option key={v}>{v}</option>
                        ))}
                      </Select>
                    )}
                  </Row>
                )}
                {used && <span className="hint">{`${used.today} requests today, ${used.month} this month (counted by KAgent).`}</span>}
              </div>
            )}
          </div>
        ))}
      </div>
      <p className={pick.missing ? "hint ui-note warn-text" : "hint ui-note"}>{pick.missing || `${k.noun} is set: ${picked?.name ?? ""}.`}</p>
      <TestRow kind={kind} missing={pick.missing} reload={reload} />
    </section>
  );
}
