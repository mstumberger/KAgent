// The tickets and the questions of the time tracker (time-tracker.md sections 5 to 7): the current ticket, when it asks to switch, and
// the breaks. Each is saved at once.
import { useState } from "react";
import { api } from "../../api";
import { useStore } from "../../store";
import { refreshTracker, useTracker } from "../../tracker";
import { GroupCard, Row, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import Select from "../Select";

const AFTER = [2, 5, 10, 15, 30];
const EVERY = [5, 15, 30, 60, 120];
const withValue = (list: number[], value: number) => (list.includes(value) ? list : [...list, value].sort((a, b) => a - b));

export function Current() {
  const v = useTracker();
  const [typed, setTyped] = useState("");
  const [error, setError] = useState("");
  const set = (ticket: string | null) =>
    api.put("/api/tracker/current", { ticket }).then(
      () => {
        setError("");
        setTyped("");
        return refreshTracker();
      },
      (e) => setError(e instanceof Error ? e.message : String(e)),
    );
  return (
    <GroupCard title="Current ticket" description="The ticket the time goes to now: what you last confirmed. It is shown on the chip, and it is what the question below is about.">
      <Row label="Current ticket">
        <div className="trk-times">
          <span data-testid="current-ticket">{v?.currentTicket?.key ?? "none"}</span>
          <input aria-label="Set the current ticket" placeholder="KA-31" value={typed} onChange={(e) => setTyped(e.target.value)} />
          <button className="primary" disabled={!typed.trim()} onClick={() => void set(typed.trim())}>
            Set
          </button>
          <button disabled={!v?.currentTicket} onClick={() => void set(null)}>
            Clear
          </button>
        </div>
      </Row>
      {error && <p className="ui-inline-bad">{error}</p>}
    </GroupCard>
  );
}

export function Switching() {
  const cfg = useStore().state?.settings?.tracker?.switch ?? {};
  const { save } = useSettingPatch();
  const put = (patch: Record<string, unknown>) => void save("tracker", { switch: patch });
  const after = cfg.afterMin ?? 5;
  const every = cfg.everyMin ?? 15;
  const quiet = cfg.notificationOnly ?? true;
  return (
    <GroupCard title="Switching tickets" description="When what you work on points at another ticket for a while (a branch with its key, a ticket in a window title, the project's ticket in progress), KAgent asks once: Switch, Stay or Not work. No answer is no change. It never asks during a call.">
      <Row label="Ask when I seem to be on another ticket">
        <Toggle title="Ask about switching" checked={cfg.ask ?? true} onChange={(ask) => put({ ask })} />
      </Row>
      <Row label="After" hint="How long the evidence must point there.">
        <Select aria-label="Ask after" value={after} onChange={(e) => put({ afterMin: Number(e.target.value) })}>
          {withValue(AFTER, after).map((m) => (
            <option key={m} value={m}>
              {m} minutes
            </option>
          ))}
        </Select>
      </Row>
      <Row label="At most once every">
        <Select aria-label="Ask at most every" value={every} onChange={(e) => put({ everyMin: Number(e.target.value) })}>
          {withValue(EVERY, every).map((m) => (
            <option key={m} value={m}>
              {m} minutes
            </option>
          ))}
        </Select>
      </Row>
      <Row label="Notification only" hint="On: the question is a notice and a desktop notification, never spoken. KAgent cannot tell whether your screen is shared, so this is the default.">
        <Toggle title="Notification only" checked={quiet} onChange={(notificationOnly) => put({ notificationOnly })} />
      </Row>
      <Row label="Speak the question" hint="Needs Notification only off. Said through an open voice session or your text-to-speech provider; never during a call.">
        <Toggle title="Speak the question" checked={cfg.spoken ?? false} disabled={quiet} onChange={(spoken) => put({ spoken })} />
      </Row>
    </GroupCard>
  );
}
