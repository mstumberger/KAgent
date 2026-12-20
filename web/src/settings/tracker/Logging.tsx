// The card "Logging to Jira" of Settings -> Time tracker (time-tracker.md section 13.1): the switch that lets the Time view log, update and
// delete worklogs by your own click (off by default), the day's cap, and the time of the review notice. Only this screen changes them.
import { useStore } from "../../store";
import { GroupCard, Row, Toggle } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";

const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;

export default function Logging() {
  const t = useStore().state?.settings?.tracker ?? {};
  const { save } = useSettingPatch();
  const on: boolean = t.jira?.logging ?? false;
  const [cap, setCap, d1] = useDraft(String(Math.round((t.jira?.dayCapMin ?? 960) / 60)));
  const [at, setAt, d2] = useDraft(t.worklog?.reviewAt ?? "16:00");
  const capOk = /^\d{1,2}$/.test(cap.trim()) && Number(cap) >= 1 && Number(cap) <= 24;
  const atOk = at.trim() === "" || TIME.test(at.trim());
  return (
    <GroupCard
      title="Logging to Jira"
      description="Off by default. When on, the Time view lets you log a day's rows to Jira, and update or delete what you logged, each time by your own click after a confirmation that lists exactly what is sent. KAgent's assistant can never do it, and cannot switch this on."
    >
      <Row label="Log to Jira from the Time view" hint="Uses the Jira backend above. One day per click; nothing is ever logged in the background.">
        <span data-testid="logging-switch">
          <Toggle title="Log to Jira from the Time view" checked={on} onChange={(logging) => void save("tracker", { jira: { logging } })} />
        </span>
      </Row>
      <Row label="Ask before a day over" hint="Hours. A day whose total in Jira would pass this needs an extra tick in the confirmation.">
        <input aria-label="Day cap hours" value={cap} onChange={(e) => setCap(e.target.value)} style={{ width: 70 }} />
      </Row>
      <Row label="Review notice at" hint="On work days, while the tracker is on: a notice that opens the day in the Time view. It never logs. Empty: no notice.">
        <input aria-label="Review time" value={at} placeholder="16:00" onChange={(e) => setAt(e.target.value)} style={{ width: 70 }} />
      </Row>
      <div className="row">
        <button
          className="primary"
          data-testid="logging-save"
          disabled={!(d1 || d2) || !capOk || !atOk}
          onClick={() => void save("tracker", { jira: { dayCapMin: Number(cap) * 60 }, worklog: { reviewAt: at.trim() } })}
        >
          Save
        </button>
        {!capOk && <span className="ui-inline-bad">1 to 24 hours.</span>}
        {!atOk && <span className="ui-inline-bad">A time like 16:00, or empty.</span>}
      </div>
    </GroupCard>
  );
}
