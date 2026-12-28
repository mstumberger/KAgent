// Voice -> Thinking: who understands what you say (voice.md), and the tools the live model may call.
import { api, type StateView, type ToolView, type VoiceBrain } from "../../api";
import { useStore } from "../../store";
import type { SectionProps } from "../registry";
import { GroupCard, Row, SectionPage, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { useLoad } from "../useLoad";
import CardState from "../form/CardState";
import { groupAbout, groupLabel } from "../groups";

/** The daemon's defaults, shown until the settings say otherwise. */
const DEFAULT_GROUPS = ["desktop", "tasks", "system", "network"];
const THINKING: { id: VoiceBrain; label: string; hint: string }[] = [
  { id: "live", label: "Live model (fastest)", hint: "The live model thinks by itself, with the tools picked below." },
  { id: "auto", label: "Live model decides", hint: "The live model answers small talk and direct commands itself and hands everything else to the chat model." },
  { id: "routed", label: "Chat model (smarter, a little slower)", hint: "The chat model thinks, with the conversation, your memory and skills, and the live model reads its answer aloud. Without a chat model the live model thinks." },
];
/** Over this many ms of median wait for the Brain, the line becomes a warning (voice-control.md section 3). */
const SLOW_MS = 4000;

export default function VoiceThinking({ title, description }: SectionProps) {
  const settings = useStore().state?.settings;
  const { save } = useSettingPatch();
  const state = useLoad(() => api.get<StateView>("/api/state"), []);
  // The groups the live model may be given: those of the registered tools.
  const registry = useLoad(() => api.get<{ tools: ToolView[] }>("/api/tools"), []);
  const thinkMs = state.data?.voice?.thinkMedianMs ?? null;
  const tools = registry.data?.tools ?? [];

  const voice = settings?.voice;
  const brain = voice?.brain ?? "live";
  const liveGroups = voice?.toolGroups ?? DEFAULT_GROUPS;
  // Every group a tool is in, and the groups the setting names that no tool has now.
  const groups = [...new Set([...tools.map((t) => t.group), ...liveGroups])].sort();
  // The live model only gets what chat may call too: a group that is off for chat is off here.
  const open = (g: string) => tools.some((t) => t.group === g && t.enabled);
  const toggle = (g: string) => void save("voice", { toolGroups: liveGroups.includes(g) ? liveGroups.filter((x) => x !== g) : [...liveGroups, g] });

  return (
    <SectionPage title={title} description={description}>
      <GroupCard title="Thinking" description="Who understands what you say and acts on it. A change applies to the next voice session.">
        <CardState load={state}>{null}</CardState>
        <CardState load={registry}>{null}</CardState>
        <Row label="Thinking" hint={THINKING.find((t) => t.id === brain)?.hint} stacked>
          <div className="row" role="radiogroup" aria-label="Thinking">
            {THINKING.map((t) => (
              <button key={t.id} type="button" role="radio" aria-checked={t.id === brain} className={t.id === brain ? "primary" : ""} onClick={() => void save("voice", { brain: t.id })}>
                {t.label}
              </button>
            ))}
          </div>
        </Row>
        {brain !== "live" && (
          <p className={thinkMs !== null && thinkMs > SLOW_MS ? "hint ui-note warn-text" : "hint ui-note"} role={thinkMs !== null && thinkMs > SLOW_MS ? "alert" : undefined}>
            {thinkMs !== null && thinkMs > SLOW_MS
              ? `The Brain took ${Math.round(thinkMs / 1000)} s on average: live answers faster.`
              : `Every request waits for the Brain (${(settings?.chatModel ?? "").split("::").pop() || "no chat model"}).`}
          </p>
        )}
        <Row label="Tools for the live model" hint="The groups the live model may call itself in the other two modes. A group that is off for chat is off here too; none picked means no tools." stacked>
          <div className="chips">
            {groups.map((g) => (
              <label key={g} className={`chip${liveGroups.includes(g) ? " on" : ""}`} title={open(g) ? groupAbout(g) : "Switch the group on for chat first (Tools page)"}>
                <input type="checkbox" checked={liveGroups.includes(g)} disabled={!open(g)} onChange={() => toggle(g)} /> {groupLabel(g)}
                {!open(g) && " (off for chat)"}
              </label>
            ))}
          </div>
        </Row>
        <Row label="Conversation context" hint="The live model hears what was discussed, your memory, the todo list and the open alerts when it connects (the other two modes).">
          <Toggle label="Conversation context" checked={voice?.context ?? true} onChange={(v) => void save("voice", { context: v })} />
        </Row>
        <Row label="Custom vocabulary" hint="Names of your projects, memories and skills are transcribed better.">
          <Toggle label="Custom vocabulary" checked={voice?.vocabulary ?? true} onChange={(v) => void save("voice", { vocabulary: v })} />
        </Row>
      </GroupCard>
    </SectionPage>
  );
}
