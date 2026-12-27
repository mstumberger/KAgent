// Settings -> Workflows -> Backtest (workflows.md section 32.5): the free space a replay needs before it starts.
import { useEffect, useState } from "react";
import { useStore } from "../../store";
import { Field } from "../ui";
import { useSettingPatch } from "../useSettingPatch";

export default function BacktestCard() {
  const settings = useStore().state?.settings;
  const { save, busy } = useSettingPatch();
  const cur = (settings?.workflows as { backtest?: { minFreeGb?: number } } | undefined)?.backtest?.minFreeGb ?? 60;
  const [gb, setGb] = useState(String(cur));
  useEffect(() => {
    setGb(String(cur));
  }, [cur]);
  const n = Number(gb);
  return (
    <section className="wf-push wf-backtest" aria-label="Backtest">
      <h4>Backtest</h4>
      <Field label="Free disk space a replay needs (GB)" hint="10 to 500. A backtest waits below it and goes on after Continue.">
        <input type="number" min={10} max={500} value={gb} disabled={!settings || busy} onChange={(e) => setGb(e.target.value)} onBlur={() => Number.isInteger(n) && n >= 10 && n <= 500 && n !== cur && void save("workflows", { backtest: { minFreeGb: n } })} />
      </Field>
    </section>
  );
}
