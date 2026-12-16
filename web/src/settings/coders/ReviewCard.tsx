// The session review (factory.md section 9.6): whether KAgent may send its finished sessions to Claude Code for a review, and how many a
// day. A session where plain code found nothing costs no run. Both settings are yours only (the agent's settings tool cannot change them).
import { useState } from "react";
import { useStore } from "../../store";
import { Field, GroupCard, Row, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";

interface ReviewSettings {
  enabled: boolean;
  sessionsPerDay: number;
}

export default function ReviewCard() {
  const { save, busy } = useSettingPatch();
  const settings = useStore().state?.settings;
  const review = settings?.review as ReviewSettings | undefined;
  const [typed, setTyped] = useState<{ base: number; text: string } | null>(null);
  const cap = review?.sessionsPerDay ?? 10;
  const text = typed && typed.base === cap ? typed.text : String(cap);
  const n = Number(text);
  const valid = Number.isInteger(n) && n >= 1 && n <= 100;
  return (
    <GroupCard title="Session review" description="On your word or button (Tickets -> Review), plain code reads today's finished sessions for what went wrong; only a session where it found something is read by Claude Code in plan mode, on your subscription. It proposes tickets; you accept, drop or join each.">
      <Row label="Allow the session review" hint="Off: the button and the agent's review action are refused.">
        <Toggle checked={review?.enabled ?? true} label="Session review" disabled={!settings || busy} onChange={(on) => void save("review", { enabled: on })} />
      </Row>
      <form
        className="ui-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (valid) void save("review", { sessionsPerDay: n }).then(() => setTyped(null));
        }}
      >
        <Field label="Sessions a day for Claude Code" hint="1 to 100. The default is 10. Counted over restarts; at the cap what code found still becomes findings.">
          <input type="number" min={1} max={100} step={1} aria-label="Sessions a day for Claude Code" value={text} disabled={!settings} onChange={(e) => setTyped({ base: cap, text: e.target.value })} />
        </Field>
        <div className="row">
          <button className="primary" type="submit" disabled={!valid || busy || !settings || n === cap}>
            Save
          </button>
        </div>
      </form>
    </GroupCard>
  );
}
