// The card "Footprint and window" of Desktop and apps (ui-settings.md section 14b, footprint.md sections 7.1 and 8.2):
// every key of settings.footprint. Switches save on change; the numbers are one form with Save.
import { useStore } from "../../store";
import { GroupCard, Row, Toggle } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";

/** One number key: its label, hint, default and the range the daemon checks (footprint_settings.rs). */
interface NumKey {
  key: "sweepHours" | "screenshotDays" | "imageDays" | "taskOutDays" | "logsMaxMb" | "cacheMaxMb" | "promptCacheMaxMb" | "auditRotateMb" | "keepAliveMinutes" | "windowCloseAfterSecs";
  label: string;
  hint: string;
  def: number;
  lo: number;
  hi: number;
}

const WINDOW_NUMS: NumKey[] = [
  { key: "windowCloseAfterSecs", label: "Close a hidden window after (seconds)", hint: "0 closes its browser at once; 0 to 3600. Ignored while the window is kept warm.", def: 0, lo: 0, hi: 3600 },
];
const KEPT_NUMS: NumKey[] = [
  { key: "sweepHours", label: "Clean up every (hours)", hint: "1 to 168.", def: 24, lo: 1, hi: 168 },
  { key: "screenshotDays", label: "Keep screenshots (days)", hint: "0 to 3650; 0 means no age limit.", def: 7, lo: 0, hi: 3650 },
  { key: "imageDays", label: "Keep images of sessions (days)", hint: "0 to 3650; 0 means never trimmed.", def: 90, lo: 0, hi: 3650 },
  { key: "taskOutDays", label: "Keep output of background tasks (days)", hint: "0 to 3650; 0 means no age limit.", def: 14, lo: 0, hi: 3650 },
  { key: "logsMaxMb", label: "Logs may take (MB)", hint: "5 to 2000.", def: 50, lo: 5, hi: 2000 },
  { key: "cacheMaxMb", label: "Cache of the window's browser (MB)", hint: "10 to 5000.", def: 200, lo: 10, hi: 5000 },
  { key: "promptCacheMaxMb", label: "Saved prompts of the local models (MB)", hint: "256 to 100000. The llama.cpp router keeps prompts on disk so a switch of models does not read them again.", def: 4096, lo: 256, hi: 100000 },
  { key: "auditRotateMb", label: "Start a new audit file at (MB)", hint: "1 to 1000.", def: 50, lo: 1, hi: 1000 },
];
const MODEL_NUMS: NumKey[] = [{ key: "keepAliveMinutes", label: "Keep a local model loaded (minutes)", hint: "0 to 240; 0 unloads it when the answer is done.", def: 10, lo: 0, hi: 240 }];
const ALL = [...WINDOW_NUMS, ...KEPT_NUMS, ...MODEL_NUMS];

/** The server's wording for a value out of range, or an empty text when it is fine. */
function rangeProblem(k: NumKey, text: string): string {
  const ok = /^\d+$/.test(text.trim()) && Number(text) >= k.lo && Number(text) <= k.hi;
  return ok ? "" : `${k.label.replace(/ \(.*\)$/, "")} must be between ${k.lo} and ${k.hi}`;
}

export default function FootprintCard() {
  const settings = useStore().state?.settings;
  const cfg = settings?.footprint ?? {};
  const { save, busy } = useSettingPatch();
  const [drafts, setDrafts, dirty] = useDraft<Record<string, string>>(Object.fromEntries(ALL.map((k) => [k.key, String(cfg[k.key] ?? k.def)])));
  const problems = ALL.map((k) => rangeProblem(k, drafts[k.key] ?? "")).filter(Boolean);
  const put = (patch: Record<string, unknown>) => void save("footprint", patch);
  const num = (k: NumKey) => (
    <Row key={k.key} label={k.label} hint={k.hint}>
      <input type="number" min={k.lo} max={k.hi} step={1} aria-label={k.label} value={drafts[k.key] ?? ""} disabled={!settings} onChange={(e) => setDrafts({ ...drafts, [k.key]: e.target.value })} />
    </Row>
  );
  const submit = () => {
    if (!dirty || problems.length) return;
    const patch: Record<string, number> = {};
    for (const k of ALL) {
      const v = Number(drafts[k.key]);
      if (v !== (cfg[k.key] ?? k.def)) patch[k.key] = v;
    }
    put(patch);
  };

  return (
    <GroupCard title="Footprint and window" description="What KAgent keeps on this machine and how its own window behaves when hidden. The defaults suit most machines.">
      <Row label="Keep a hidden window warm" hint="On: the window's browser stays alive when hidden (faster to show, more memory). Off: it is closed and reopened where you were.">
        <Toggle title="Keep a hidden window warm" checked={cfg.windowKeepWarm ?? false} disabled={!settings} onChange={(v) => put({ windowKeepWarm: v })} />
      </Row>
      <Row label="Memory flags on the window" hint="Start the window's browser with the memory-saving flags. Turn off if the microphone or the orb breaks.">
        <Toggle title="Memory flags on the window" checked={cfg.windowFlags ?? true} disabled={!settings} onChange={(v) => put({ windowFlags: v })} />
      </Row>
      <Row label="Unload an idle local model" hint="Unload a local model KAgent loaded when nobody used it for its keep-alive.">
        <Toggle title="Unload an idle local model" checked={cfg.unloadIdle ?? true} disabled={!settings} onChange={(v) => put({ unloadIdle: v })} />
      </Row>
      <Row label="Save power on battery" hint="Slow the background work while on battery.">
        <Toggle title="Save power on battery" checked={cfg.batterySaver ?? true} disabled={!settings} onChange={(v) => put({ batterySaver: v })} />
      </Row>
      {[...WINDOW_NUMS, ...KEPT_NUMS, ...MODEL_NUMS].map(num)}
      <div className="row">
        <button className="primary" disabled={!dirty || problems.length > 0 || busy || !settings} onClick={submit}>
          Save
        </button>
        {problems.map((p) => (
          <span key={p} className="ui-inline-bad">
            {p}
          </span>
        ))}
      </div>
    </GroupCard>
  );
}
