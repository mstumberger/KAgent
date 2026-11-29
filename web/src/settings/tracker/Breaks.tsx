// The breaks (time-tracker.md section 7): stretch, eyes, lunch and the end of the day. Each is a notice with Done, Snooze 10 min and Not now;
// spoken only when switched on here, and never in a call.
import { useStore } from "../../store";
import { GroupCard, Row, Toggle } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";
import Select from "../Select";

const STRETCH = [30, 40, 50, 60, 90];
const EYES = [15, 20, 30, 45];
const withValue = (list: number[], value: number) => (list.includes(value) ? list : [...list, value].sort((a, b) => a - b));
const TIME = /^([01]?\d|2[0-3]):[0-5]\d$/;

export default function Breaks() {
  const b = useStore().state?.settings?.tracker?.breaks ?? {};
  const { save } = useSettingPatch();
  const put = (patch: Record<string, unknown>) => void save("tracker", { breaks: patch });
  const stretch = b.stretch ?? { on: true, min: 50 };
  const eyes = b.eyes ?? { on: true, min: 20 };
  const [from, setFrom, dirty] = useDraft(b.lunchFrom ?? "12:00");
  const valid = TIME.test(from.trim());
  return (
    <GroupCard title="Breaks" description="Reminders to move, rest your eyes and eat, by the clock and by how long you have been at it. Each is a notice with Done, Snooze 10 min and Not now, and three snoozes in a row turn it off for the day. They are quiet in a call.">
      <Row label="Stretch" hint="After this long of continuous activity. Five minutes away start it over.">
        <div className="trk-times">
          <Toggle title="Stretch reminder" checked={stretch.on} onChange={(on) => put({ stretch: { on, min: stretch.min } })} />
          <Select aria-label="Stretch after" value={stretch.min} onChange={(e) => put({ stretch: { on: stretch.on, min: Number(e.target.value) } })}>
            {withValue(STRETCH, stretch.min).map((m) => (
              <option key={m} value={m}>
                {m} minutes
              </option>
            ))}
          </Select>
        </div>
      </Row>
      <Row label="Eyes" hint="A quiet notice and a hint in the tray every so many minutes of screen time; never spoken.">
        <div className="trk-times">
          <Toggle title="Eyes reminder" checked={eyes.on} onChange={(on) => put({ eyes: { on, min: eyes.min } })} />
          <Select aria-label="Eyes every" value={eyes.min} onChange={(e) => put({ eyes: { on: eyes.on, min: Number(e.target.value) } })}>
            {withValue(EYES, eyes.min).map((m) => (
              <option key={m} value={m}>
                {m} minutes
              </option>
            ))}
          </Select>
        </div>
      </Row>
      <Row label="Lunch" hint="From this time, when you have not had a break of 20 minutes since 11:00. Lunch is never a worklog row.">
        <div className="trk-times">
          <Toggle title="Lunch reminder" checked={b.lunch ?? true} onChange={(lunch) => put({ lunch })} />
          <input aria-label="Lunch from" value={from} onChange={(e) => setFrom(e.target.value)} />
          <button disabled={!dirty || !valid} onClick={() => put({ lunchFrom: from.trim().padStart(5, "0") })}>
            Save time
          </button>
        </div>
      </Row>
      <Row label="End of day" hint="At the end of your work hours: the hours worked, and one note when you are still at it 30 minutes later.">
        <Toggle title="End of day reminder" checked={b.endOfDay ?? true} onChange={(endOfDay) => put({ endOfDay })} />
      </Row>
      <Row label="Speak them" hint="Through an open voice session, else your text-to-speech provider (Settings, Voice). With neither, a notice only. Never in a call.">
        <Toggle title="Speak the reminders" checked={b.spoken ?? false} onChange={(spoken) => put({ spoken })} />
      </Row>
    </GroupCard>
  );
}
