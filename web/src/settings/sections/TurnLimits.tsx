// Tools and permissions -> Limits: how far one message may go (S40).
import { type FormEvent } from "react";
import { useStore } from "../../store";
import type { SectionProps } from "../registry";
import { Field, GroupCard, SectionPage } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";

const LIMITS = { maxIterations: 40, silentRounds: 8, approvalTimeoutSec: 600 };
type Numberish = number | null;
const positive = (n: Numberish) => n === null || (Number.isInteger(n) && n > 0);
// 0 switches the reminder off (config.md section 2).
const rounds = (n: Numberish) => n === null || (Number.isInteger(n) && n >= 0 && n <= 100);
const number = (v: string): Numberish => (v.trim() === "" ? null : Number(v));

export default function TurnLimits({ title, description }: SectionProps) {
  const settings = useStore().state?.settings;
  const { save } = useSettingPatch();
  const [limits, setLimits, limitsDirty] = useDraft<{ maxIterations: Numberish; silentRounds: Numberish; approvalTimeoutSec: Numberish }>({
    maxIterations: settings?.maxIterations ?? LIMITS.maxIterations,
    silentRounds: settings?.silentRounds ?? LIMITS.silentRounds,
    approvalTimeoutSec: settings?.approvalTimeoutSec ?? LIMITS.approvalTimeoutSec,
  });
  const limitsOk = positive(limits.maxIterations) && rounds(limits.silentRounds) && positive(limits.approvalTimeoutSec);
  // One PUT per changed key.
  const saveLimits = (e: FormEvent) => {
    e.preventDefault();
    const { maxIterations, silentRounds, approvalTimeoutSec } = limits;
    if (maxIterations === null || silentRounds === null || approvalTimeoutSec === null) return;
    if (maxIterations !== (settings?.maxIterations ?? LIMITS.maxIterations)) void save("maxIterations", maxIterations);
    if (silentRounds !== (settings?.silentRounds ?? LIMITS.silentRounds)) void save("silentRounds", silentRounds);
    if (approvalTimeoutSec !== (settings?.approvalTimeoutSec ?? LIMITS.approvalTimeoutSec)) void save("approvalTimeoutSec", approvalTimeoutSec);
  };

  return (
    <SectionPage title={title} description={description}>
      <GroupCard title="Limits of a turn" description="How far one message may go.">
        <form className="ui-form" onSubmit={saveLimits}>
          <div className="ui-form-grid">
            <Field label="Max iterations" hint="Tool calls and replies one turn may take before it stops.">
              <input type="number" min={1} value={limits.maxIterations ?? ""} onChange={(e) => setLimits({ ...limits, maxIterations: number(e.target.value) })} />
            </Field>
            <Field label="Words after silent rounds" hint="Tool rounds in a row with no word to you before KAgent is told to say what it is doing. 0 is off.">
              <input type="number" min={0} max={100} value={limits.silentRounds ?? ""} onChange={(e) => setLimits({ ...limits, silentRounds: number(e.target.value) })} />
            </Field>
            <Field label="Approval timeout (seconds)" hint="How long an approval card waits before the call counts as refused.">
              <input type="number" min={1} value={limits.approvalTimeoutSec ?? ""} onChange={(e) => setLimits({ ...limits, approvalTimeoutSec: number(e.target.value) })} />
            </Field>
          </div>
          <div className="row">
            <button className="primary" type="submit" disabled={!limitsDirty || !limitsOk}>
              Save limits
            </button>
            {!limitsOk && limitsDirty && <span className="ui-inline-bad">Max iterations and the timeout are whole numbers above 0; silent rounds 0 to 100.</span>}
          </div>
        </form>
      </GroupCard>
    </SectionPage>
  );
}
