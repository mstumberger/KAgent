import { useState } from "react";
import FormBar from "../src/settings/form/FormBar";
import NumberField from "../src/settings/form/NumberField";
import SecretField from "../src/settings/form/SecretField";
import TimeRange from "../src/settings/form/TimeRange";
import { numberProblem, parseRange } from "../src/settings/form/limits";
import { GroupCard, Row } from "../src/settings/ui";
import { useCardForm } from "../src/settings/useCardForm";
import { answer } from "./fakes";

export default function FormCard() {
  const [stored, setStored] = useState({ retries: "3", hours: "7:00-9:00" });
  const [hasKey, setHasKey] = useState(false);
  const form = useCardForm({
    stored,
    check: (d) => ({ retries: numberProblem(d.retries, 1, 10), hours: parseRange(d.hours) ? "" : "both times are needed, HH:MM" }),
    save: async (changed) => {
      const ok = await answer("save", changed);
      if (ok) setStored((s) => ({ ...s, ...changed }));
      return ok;
    },
  });
  return (
    <GroupCard title="Typed" id="card-form">
      <form className="ui-form">
        <Row label="Retries" hint="From 1 to 10, default 3.">
          <NumberField lo={1} hi={10} unit="times" value={form.draft.retries} problem={form.problems.retries} onChange={(retries) => form.set({ retries })} />
        </Row>
        <Row label="Night hours" hint="From and to.">
          <TimeRange ariaLabel="Night hours" value={form.draft.hours} problem={form.problems.hours} onChange={(hours) => form.set({ hours })} />
        </Row>
        <Row label="Service key" hint="Kept in the keyring.">
          <SecretField
            what="key"
            ariaLabel="Test key"
            stored={hasKey}
            onSave={async (v) => {
              const ok = await answer("secret", v.length);
              if (ok) setHasKey(true);
              return ok;
            }}
            onRemove={async () => {
              const ok = await answer("remove");
              if (ok) setHasKey(false);
              return ok;
            }}
          />
        </Row>
        <FormBar form={form} />
        {/* Another window saved: the stored value changes under the card. */}
        <button type="button" data-testid="elsewhere" onClick={() => setStored((s) => ({ ...s, retries: s.retries === "3" ? "9" : "3" }))}>
          Change the stored number
        </button>
      </form>
    </GroupCard>
  );
}
