// Worktrees and notices (coders.md sections 8.1 and 8.4): whether an edit run works on its own branch in its own worktree, and when a
// run that ends tells you. Yours only: every coders.* key is refused to the agent's settings tool.
import { useState } from "react";
import { useStore } from "../../store";
import { Field, GroupCard, Row, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";

interface RunSettings {
  worktree?: boolean;
  notifyDesktop?: boolean;
  notifyTelegram?: boolean;
  notifyAfterMin?: number;
}

export default function RunsCard() {
  const { save, busy } = useSettingPatch();
  const settings = useStore().state?.settings;
  const c = settings?.coders as RunSettings | undefined;
  const after = c?.notifyAfterMin ?? 2;
  const [typed, setTyped] = useState<{ base: number; text: string } | null>(null);
  const text = typed && typed.base === after ? typed.text : String(after);
  const n = Number(text);
  const valid = text.trim() !== "" && Number.isInteger(n) && n >= 0 && n <= 120;
  return (
    <div className="cd-runs">
    <GroupCard title="Worktrees and notices" description="Where a run that edits works, and when a run that ends tells you. KAgent never merges, pushes or removes a run's branch by itself.">
      <Row label="Own worktree for edit runs" hint="In a git repository with a commit, an edit run works on its own branch (kagent/coder/...) in .kagent/worktrees, so two runs and your own edits never collide. Your checkout is never switched or changed. Off: in the project folder itself.">
        <Toggle checked={c?.worktree ?? true} label="Worktree" disabled={!settings || busy} onChange={(on) => void save("coders", { worktree: on })} />
      </Row>
      <form
        className="ui-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (valid) void save("coders", { notifyAfterMin: n }).then(() => setTyped(null));
        }}
      >
        <Field label="Notify after (minutes)" hint="0 to 120. The default is 2. A run that finished after at least this long tells you; 0: every run. A run that failed always tells you; one you stopped never does.">
          <input type="number" min={0} max={120} step={1} aria-label="Notify after minutes" value={text} disabled={!settings} onChange={(e) => setTyped({ base: after, text: e.target.value })} />
        </Field>
        <div className="row">
          <button className="primary" type="submit" disabled={!valid || busy || !settings || n === after}>
            Save
          </button>
          {!valid && <span className="ui-inline-bad">A whole number from 0 to 120.</span>}
        </div>
      </form>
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
