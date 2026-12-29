// Voice: the live model, the voice, the look of the orb, pausing media and what starts by itself.
// The Voice tab keeps the live stage (orb, talk button, transcript) and links here.
import { useState, useSyncExternalStore } from "react";
import { api, type Template } from "../../api";
import { voice as ctl } from "../../voice/controller";
import { ORB_THEMES, normalizeTheme, type OrbTheme } from "../../voice/Orb";
import { useStore } from "../../store";
import type { SectionProps } from "../registry";
import { GroupCard, Row, SectionPage, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import Select from "../Select";
import CardState from "../form/CardState";
import { useLoad } from "../useLoad";

const ORB = "kagent.orb";
/** The live model that thinks longer before it speaks (voice.md section 8). */
const EXTENDED = "extended-thinking";
const EXTENDED_HINT = "slower, more thorough";
const IDLE_DEFAULT = 10;

/** Minutes without speech after which a session that started by itself ends (1 to 120); saved when it is left or Enter is pressed. */
function IdleMinutes({ value, disabled, onSave }: { value: number; disabled: boolean; onSave: (minutes: number) => void }) {
  const [text, setText] = useState(String(value));
  const minutes = Number(text);
  const ok = Number.isInteger(minutes) && minutes >= 1 && minutes <= 120;
  const commit = () => {
    if (ok && minutes !== value) onSave(minutes);
  };
  return (
    <>
      <input
        type="number"
        min={1}
        max={120}
        step={1}
        aria-label="Stop listening after minutes without speech"
        value={text}
        disabled={disabled}
        onChange={(e) => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit();
        }}
      />
      {!ok && <span className="ui-inline-bad">A whole number from 1 to 120.</span>}
    </>
  );
}

const readLook = (): OrbTheme => normalizeTheme(localStorage.getItem(ORB));

// The Voice tab and the `ui` tool change the look through this event.
function subscribeLook(notify: () => void) {
  window.addEventListener("kagent-orb", notify);
  return () => {
    window.removeEventListener("kagent-orb", notify);
  };
}

export default function VoiceSection({ title, description }: SectionProps) {
  const settings = useStore().state?.settings;
  const { save } = useSettingPatch();
  const templates = useLoad(() => api.get<Template[] | { templates: Template[] }>("/api/providers/templates"), []);
  const models = useLoad(() => api.get<Record<string, { ref: string }[]>>("/api/models"), []);
  const t = templates.data;
  const voices = [...new Set((t ? (Array.isArray(t) ? t : t.templates) : []).flatMap((x) => x.voices ?? []))];
  const liveModels = models.data?.live ?? [];
  // The slider moves at once (the page applies it live); the setting is saved when it is let go.
  const [dragging, setDragging] = useState<number | null>(null);
  const look = useSyncExternalStore(subscribeLook, readLook, readLook);

  const liveModel = settings?.liveModel ?? "";
  const liveVoice = settings?.liveVoice ?? "Kore";
  const voice = settings?.voice;
  const listenOnStart = voice?.listenOnStart ?? false;
  const idleMinutes = voice?.listenOnStartIdleMinutes ?? IDLE_DEFAULT;
  const setLook = (t: OrbTheme) => {
    localStorage.setItem(ORB, t);
    window.dispatchEvent(new Event("kagent-orb"));
  };
  // The hint of a model is part of its line: a list has nothing beside it.
  const line = (ref: string) => (ref.endsWith(EXTENDED) ? `${ref} (${EXTENDED_HINT})` : ref);

  return (
    <SectionPage title={title} description={description}>
      <GroupCard title="Live session" description="What listens and speaks while you talk to KAgent.">
        <CardState load={models}>{null}</CardState>
        <CardState load={templates}>{null}</CardState>
        <Row label="Live model" hint="A Gemini *-live model. Add a Gemini provider in Models first.">
          <Select aria-label="Live model" value={liveModel} onChange={(e) => void save("liveModel", e.target.value)}>
            <option value="">(none)</option>
            {liveModels.map((m) => (
              <option key={m.ref} value={m.ref}>
                {line(m.ref)}
              </option>
            ))}
          </Select>
        </Row>
        {liveModel.endsWith(EXTENDED) && <p className="hint ui-note">{liveModel}: {EXTENDED_HINT}.</p>}
        <Row label="Voice" hint="The voice that reads the answers.">
          <Select aria-label="Voice" value={liveVoice} onChange={(e) => void save("liveVoice", e.target.value)}>
            {[liveVoice, ...voices.filter((v) => v !== liveVoice)].map((v) => (
              <option key={v}>{v}</option>
            ))}
          </Select>
        </Row>
        <Row label="Volume" hint="How loud KAgent speaks. Not the system volume.">
          <input
            type="range"
            aria-label="Volume"
            min={0}
            max={100}
            step={5}
            value={dragging ?? voice?.volume ?? 100}
            onChange={(e) => {
              setDragging(Number(e.target.value));
              ctl.setSettingsVolume(Number(e.target.value));
            }}
            onPointerUp={(e) => {
              void save("voice", { volume: Number(e.currentTarget.value) });
              setDragging(null);
            }}
            onKeyUp={(e) => {
              void save("voice", { volume: Number(e.currentTarget.value) });
              setDragging(null);
            }}
          />
          <span className="hint">{dragging ?? voice?.volume ?? 100}%</span>
        </Row>
        <Row label="Look" hint="The orb on the Voice tab.">
          <Select aria-label="Look" value={look} onChange={(e) => setLook(e.target.value as OrbTheme)}>
            {ORB_THEMES.map((t) => (
              <option key={t}>{t}</option>
            ))}
          </Select>
        </Row>
        <Row label="Pause media" hint="Music and videos pause while a voice session is open.">
          <Toggle label="Pause media" checked={voice?.pauseMedia ?? true} onChange={(v) => void save("voice", { pauseMedia: v })} />
        </Row>
      </GroupCard>
      <GroupCard title="At start" description="Done by itself after login.">
        <Row label="Listen on start" hint="Opens KAgent's window and starts a voice session after login.">
          <Toggle label="Listen on start" checked={listenOnStart} onChange={(v) => void save("voice", { listenOnStart: v })} />
        </Row>
        <p className="hint ui-note">The microphone turns on by itself after login. The chip in the title bar and the tray icon show it; say 'stop listening' or click the chip to end it.</p>
        <Row label="Stop after" hint="Minutes without you speaking, 1 to 120. Only for a session that started by itself.">
          <IdleMinutes key={idleMinutes} value={idleMinutes} disabled={!listenOnStart} onSave={(m) => void save("voice", { listenOnStartIdleMinutes: m })} />
        </Row>
        <Row label="Say the greeting out loud" hint={listenOnStart ? "The greeting of the notification is also said at the start of that session, once." : "Needs Listen on start."}>
          <Toggle label="Say the greeting out loud" checked={settings?.startup?.greeting?.spoken ?? false} disabled={!listenOnStart} onChange={(v) => void save("startup", { greeting: { spoken: v } })} />
        </Row>
      </GroupCard>
    </SectionPage>
  );
}
