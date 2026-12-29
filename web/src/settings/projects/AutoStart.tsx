// "Start work when I move a ticket to todo" (factory.md sections 12.2 and 12.11): the project's switch, `desk.auto[<folder>].on`, off by
// default. It is a protected setting: this window is the owner. Switching it on says first what it means.
import { useState } from "react";
import { useStore } from "../../store";
import { Confirm, GroupCard, Row, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";

interface DeskSettings {
  planModel?: string;
  plansPerDay?: number;
}

const LABEL = "Start work when I move a ticket to todo";

const OFF =
  "Off: moving a ticket to todo starts nothing. A new ticket that is ready is still planned at once while Ticket plans -> plan at once is on.";

function meaning(desk: DeskSettings): string {
  // Left out of the settings while unset: the daemon then asks for fable (config.md section 31); "" names no model.
  const name = desk.planModel ?? "fable";
  const model = name ? `the model ${name}` : "the coding agent profile's own model";
  return (
    `When you move a ready ticket of this project to To do, Claude Code plans it with ${model}, at most ${desk.plansPerDay ?? 10} plans a day, ` +
    "on your subscription. Only the PLAN starts: the build still waits for your Go. Fable may be billed as usage credits."
  );
}

/** `on` is the daemon's word for this folder, however a key of `desk.auto` spells it. */
export default function AutoStart({ path, on }: { path: string; on: boolean }) {
  const { save, busy } = useSettingPatch();
  const settings = useStore().state?.settings;
  const desk = (settings?.desk ?? {}) as DeskSettings;
  const [asking, setAsking] = useState(false);
  const set = (value: boolean) => void save("desk", { auto: { [path]: { on: value } } });
  return (
    <GroupCard title="Start work" description="A ticket you move to To do in this project is planned by itself. The build waits for your Go.">
      <Row label={LABEL} hint={on ? meaning(desk) : OFF}>
        <Toggle checked={on} disabled={!settings || busy} onChange={(value) => (value ? setAsking(true) : set(false))} />
      </Row>
      {asking && (
        <Confirm
          title="Start work when you move a ticket to To do?"
          body={meaning(desk)}
          confirmLabel="Switch on"
          onCancel={() => setAsking(false)}
          onConfirm={() => {
            setAsking(false);
            set(true);
          }}
        />
      )}
    </GroupCard>
  );
}
