// What is recorded when (time-tracker.md section 4): the work days and hours, the work folders and included applications, the exclusions.
// A text area holds one entry a line; Save writes the whole list.
import { useStore } from "../../store";
import { Field, GroupCard, Row } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";

/** What the daemon uses while the owner has not saved a list (`tracker/settings.rs`): the page shows the same. */
const DEFAULT_EXCLUDE_APPS = ["keepassxc", "keepass", "bitwarden", "1password", "lastpass", "enpass", "dashlane", "proton pass", "seahorse"];
const DEFAULT_EXCLUDE_TITLES = ["private browsing", "incognito", "inprivate", "(private)", "banking", "e-banka", "paypal", "iban", "health", "zdravj", "medical", "patient", "pharmacy", "lekarna"];

const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const TIME = /^([01]?\d|2[0-3]):[0-5]\d$/;

const lines = (text: string) => text.split("\n").map((l) => l.trim()).filter(Boolean);

function Lines({ label, hint, value, onSave, name }: { label: string; hint: string; value: string[]; onSave: (v: string[]) => void; name: string }) {
  const [text, setText, dirty] = useDraft(value.join("\n"));
  return (
    <Field label={label} hint={hint}>
      <textarea className="trk-lines" name={name} value={text} spellCheck={false} onChange={(e) => setText(e.target.value)} />
      <span className="row">
        <button className="primary" disabled={!dirty} onClick={() => onSave(lines(text))}>
          Save {label.toLowerCase()}
        </button>
      </span>
    </Field>
  );
}

function Hours() {
  const cfg = useStore().state?.settings?.tracker ?? {};
  const { save } = useSettingPatch();
  const [days, setDays, daysDirty] = useDraft(cfg.workDays ?? [1, 2, 3, 4, 5]);
  const [start, setStart, startDirty] = useDraft(cfg.workStart ?? "08:00");
  const [end, setEnd, endDirty] = useDraft(cfg.workEnd ?? "16:30");
  const valid = TIME.test(start.trim()) && TIME.test(end.trim()) && start.trim() < end.trim().padStart(5, "0") && days.length > 0;
  const dirty = daysDirty || startDirty || endDirty;
  return (
    <GroupCard title="Work hours" description="Time is recorded only inside these hours, unless you press Record now. Everything outside them is not even looked at.">
      <Row label="Work days">
        <div className="trk-days" role="group" aria-label="Work days">
          {DAYS.map((d, i) => (
            <label key={d}>
              <input type="checkbox" checked={days.includes(i + 1)} onChange={(e) => setDays(e.target.checked ? [...days, i + 1].sort() : days.filter((x) => x !== i + 1))} />
              {d}
            </label>
          ))}
        </div>
      </Row>
      <Row label="Hours" hint="From and to, HH:MM.">
        <div className="trk-times">
          <input aria-label="Work starts" value={start} onChange={(e) => setStart(e.target.value)} />
          <input aria-label="Work ends" value={end} onChange={(e) => setEnd(e.target.value)} />
        </div>
      </Row>
      <div className="row">
        <button className="primary" disabled={!dirty || !valid} onClick={() => void save("tracker", { workDays: days, workStart: start.trim().padStart(5, "0"), workEnd: end.trim().padStart(5, "0") })}>
          Save work hours
        </button>
        {!valid && dirty && <span className="ui-inline-bad">Write the times as HH:MM, start before end, with at least one day.</span>}
      </div>
    </GroupCard>
  );
}

function Scope() {
  const cfg = useStore().state?.settings?.tracker ?? {};
  const { save } = useSettingPatch();
  const put = (patch: Record<string, unknown>) => void save("tracker", patch);
  return (
    <GroupCard title="What counts as work" description="With work folders or included applications set, only a window whose project is under a work folder, or whose application is on the list, is recorded with its title; everything else is recorded as time outside work, with no title and no detail. Exclusions always win.">
      <Lines name="workFolders" label="Work folders" hint="One folder a line, an absolute path or ~/... A project is found in a terminal by the folder of its foreground program, and in an IDE by its project name two levels under these." value={cfg.workFolders ?? []} onSave={(v) => put({ workFolders: v })} />
      <Lines name="includeApps" label="Included applications" hint="One name a line, part of the application's class: always work, wherever the window is." value={cfg.includeApps ?? []} onSave={(v) => put({ includeApps: v })} />
      <Lines name="excludeApps" label="Excluded applications" hint="Recorded only as excluded time: no title, no name. Password managers are on by default." value={cfg.excludeApps ?? DEFAULT_EXCLUDE_APPS} onSave={(v) => put({ excludeApps: v })} />
      <Lines name="excludeTitles" label="Excluded titles" hint="A word or phrase in a window title (not case sensitive). Private browser windows, banking and health words are on by default." value={cfg.excludeTitles ?? DEFAULT_EXCLUDE_TITLES} onSave={(v) => put({ excludeTitles: v })} />
    </GroupCard>
  );
}
export { Hours, Scope };
