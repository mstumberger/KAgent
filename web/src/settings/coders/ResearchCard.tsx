// Machine research (coders.md section 14): Claude Code answers a long "why" question about this computer by reading it through KAgent's
// read-only tools only, on your subscription. What it reads goes to Anthropic. The switch and the day's cap are yours only (the agent's
// settings tool cannot change them).
import { useState } from "react";
import { useStore } from "../../store";
import { Field, GroupCard, Row, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";

interface ResearchSettings {
  research?: boolean;
  researchPerDay?: number;
}

export default function ResearchCard() {
  const { save, busy } = useSettingPatch();
  const settings = useStore().state?.settings;
  const coders = settings?.coders as ResearchSettings | undefined;
  const [typed, setTyped] = useState<{ base: number; text: string } | null>(null);
  const cap = coders?.researchPerDay ?? 10;
  const text = typed && typed.base === cap ? typed.text : String(cap);
  const n = Number(text);
  const valid = Number.isInteger(n) && n >= 1 && n <= 100;
  return (
    <GroupCard
      title="Machine research"
      description="A long question about this computer (why is it slow, what filled the disk) can go to Claude Code. It reads the machine only through KAgent's read-only tools, changes nothing, and has no shell or file tool of its own. What it reads goes to Anthropic. A change it recommends is made by KAgent's own tools, each with your card."
    >
      <div className="cd-research" data-on={(coders?.research ?? true) ? "true" : "false"}>
        <Row label="Let Claude Code research this computer" hint="Off: a research run is refused before its card, and a ticket for this computer waits.">
          <Toggle checked={coders?.research ?? true} label="Machine research" disabled={!settings || busy} onChange={(on) => void save("coders", { research: on })} />
        </Row>
        <form
          className="ui-form"
          onSubmit={(e) => {
            e.preventDefault();
            if (valid) void save("coders", { researchPerDay: n }).then(() => setTyped(null));
          }}
        >
          <Field label="Research runs a day" hint="1 to 100. The default is 10. Counted over restarts; at the cap a run is refused until tomorrow.">
            <input type="number" min={1} max={100} step={1} aria-label="Research runs a day" value={text} disabled={!settings} onChange={(e) => setTyped({ base: cap, text: e.target.value })} />
          </Field>
          <div className="row">
            <button className="primary" type="submit" aria-label="Save research runs a day" disabled={!valid || busy || !settings || n === cap}>
              Save
            </button>
          </div>
        </form>
      </div>
    </GroupCard>
  );
}
