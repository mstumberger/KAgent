// Watchers: when they hold back notifications that can wait.
import { useStore } from "../../store";
import type { SectionProps } from "../registry";
import FormBar from "../form/FormBar";
import TimeRange from "../form/TimeRange";
import { parseRange } from "../form/limits";
import { GroupCard, Row, SectionPage, Toggle } from "../ui";
import { useCardForm } from "../useCardForm";
import { useSettingPatch } from "../useSettingPatch";

/** `23:00-07:00`: from and to, over midnight allowed. */
const DEFAULT = "23:00-07:00";

export default function Watchers({ title, description }: SectionProps) {
  const settings = useStore().state?.settings;
  const { save } = useSettingPatch();
  const form = useCardForm({
    stored: { quietHours: settings?.watchers?.quietHours ?? DEFAULT },
    check: (d) => ({ quietHours: parseRange(d.quietHours) ? "" : "both times are needed, HH:MM" }),
    save: async (changed) => !!(await save("watchers", changed)),
  });

  return (
    <SectionPage title={title} description={description}>
      <GroupCard title="Quiet hours" description="No non-critical notifications in this window of the day.">
        <form className="ui-form">
          <Row label="Quiet hours" hint="From and to. A window over midnight is allowed.">
            <TimeRange ariaLabel="Quiet hours" value={form.draft.quietHours} problem={form.problems.quietHours} onChange={(quietHours) => form.set({ quietHours })} />
          </Row>
          <FormBar form={form} />
        </form>
      </GroupCard>
      <GroupCard title="Spoken alerts" description="Said in an open voice session, at a pause, at most 3 in 10 minutes. Network alerts have their own switch in Settings -> Network.">
        <Toggle
          checked={settings?.watchers?.spoken ?? false}
          onChange={(v) => void save("watchers", { spoken: v })}
          label="Say review and high alerts out loud (quiet hours keep review alerts silent)"
        />
      </GroupCard>
    </SectionPage>
  );
}
