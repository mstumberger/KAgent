// Worktrees and notices (coders.md sections 8.1 and 8.4): whether an edit run works on its own branch in its own worktree, how many
// worktrees a project may keep, and when a run that ends tells you. Yours only: every coders.* key is refused to the agent's settings tool.
import { useState } from "react";
import { useStore } from "../../store";
import { Field, GroupCard, Row, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";

interface RunSettings {
  worktree?: boolean;
  notifyDesktop?: boolean;
  notifyTelegram?: boolean;
  notifyAfterMin?: number;
  maxWorktrees?: number;
}

/** One whole number of `coders` with its own Save. */
function NumberSetting(props: { name: "notifyAfterMin" | "maxWorktrees"; label: string; aria: string; hint: string; value: number; min: number; max: number }) {
  const { save, busy } = useSettingPatch();
  const settings = useStore().state?.settings;
  const { name, value, min, max } = props;
  const [typed, setTyped] = useState<{ base: number; text: string } | null>(null);
  const text = typed && typed.base === value ? typed.text : String(value);
  const n = Number(text);
  const valid = text.trim() !== "" && Number.isInteger(n) && n >= min && n <= max;
  return (
    <form
      className="ui-form"
      onSubmit={(e) => {
        e.preventDefault();
        if (valid) void save("coders", { [name]: n }).then(() => setTyped(null));
      }}
    >
      <Field label={props.label} hint={props.hint}>
        <input type="number" min={min} max={max} step={1} aria-label={props.aria} value={text} disabled={!settings} onChange={(e) => setTyped({ base: value, text: e.target.value })} />
      </Field>
      <div className="row">
        <button className="primary" type="submit" disabled={!valid || busy || !settings || n === value}>
          Save
        </button>
        {!valid && <span className="ui-inline-bad">A whole number from {min} to {max}.</span>}
      </div>
    </form>
  );
}

export default function RunsCard() {
  const { save, busy } = useSettingPatch();
  const settings = useStore().state?.settings;
  const c = settings?.coders as RunSettings | undefined;
  return (
    <div className="cd-runs">
    <GroupCard title="Worktrees and notices" description="Where a run that edits works, and when a run that ends tells you. KAgent never merges or pushes a run's branch; it removes a worktree only when the run left nothing in it.">
      <Row label="Own worktree for edit runs" hint="In a git repository with a commit, an edit run works on its own branch (kagent/coder/...) in .kagent/worktrees, so two runs and your own edits never collide. Your checkout is never switched or changed. Off: in the project folder itself.">
        <Toggle checked={c?.worktree ?? true} label="Worktree" disabled={!settings || busy} onChange={(on) => void save("coders", { worktree: on })} />
      </Row>
      <NumberSetting name="maxWorktrees" label="Worktrees per project" aria="Worktrees per project" min={1} max={50} value={c?.maxWorktrees ?? 10} hint="1 to 50. The default is 10. Each kept worktree is a whole checkout plus what the run built in it; past this many a new run is refused until you remove some (coder_sessions lists them)." />
      <NumberSetting name="notifyAfterMin" label="Notify after (minutes)" aria="Notify after minutes" min={0} max={120} value={c?.notifyAfterMin ?? 2} hint="0 to 120. The default is 2. A run that finished after at least this long tells you; 0: every run. A run that failed always tells you; one you stopped never does." />
      <Row label="Desktop notification" hint="Besides the toast in KAgent's window. The text names the job, the tool, the folder and how it ended, never what the run wrote.">
        <Toggle checked={c?.notifyDesktop ?? true} label="Desktop" disabled={!settings || busy} onChange={(on) => void save("coders", { notifyDesktop: on })} />
      </Row>
      <Row label="Telegram" hint="The same line in the paired Telegram chat.">
        <Toggle checked={c?.notifyTelegram ?? false} label="Telegram" disabled={!settings || busy} onChange={(on) => void save("coders", { notifyTelegram: on })} />
      </Row>
    </GroupCard>
    </div>
  );
}
