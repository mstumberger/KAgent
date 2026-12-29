// Settings -> Workflows -> Scorecard, Backtest (workflows.md section 32.5): the free space a replay needs before it starts.
import NumberField from "../form/NumberField";
import FormBar from "../form/FormBar";
import { useStore } from "../../store";
import { GroupCard, Row } from "../ui";
import { useCardForm } from "../useCardForm";
import { useSettingPatch } from "../useSettingPatch";

export default function BacktestCard() {
  const settings = useStore().state?.settings;
  const { save } = useSettingPatch();
  const stored = (settings?.workflows as { backtest?: { minFreeGb?: number } } | undefined)?.backtest?.minFreeGb ?? 60;
  const form = useCardForm({
    stored: { minFreeGb: String(stored) },
    check: (d) => {
      const n = Number(d.minFreeGb);
      return Number.isInteger(n) && n >= 10 && n <= 500 ? {} : { minFreeGb: "must be between 10 and 500" };
    },
    save: async (changed) => !!(await save("workflows", { backtest: { minFreeGb: Number(changed.minFreeGb) } })),
  });
  return (
    <GroupCard title="Backtest" id="backtest">
      <form className="ui-form" onSubmit={(e) => { e.preventDefault(); form.submit(); }}>
        <Row label="Free disk space needed" hint="A replay waits below this and goes on after Continue. 10 to 500, default 60.">
          <NumberField value={form.draft.minFreeGb} onChange={(minFreeGb) => form.set({ minFreeGb })} lo={10} hi={500} unit="GB" problem={form.problems.minFreeGb} disabled={!settings || form.busy} />
        </Row>
        <FormBar form={form} />
      </form>
    </GroupCard>
  );
}
