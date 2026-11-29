// The urgency table of Settings -> Markets (markets.md section 7): the first rule that matches wins; a model's opinion alone never makes "now".
import type { MarketRule } from "../../api";
import { DEFAULT_RULES } from "./defaults";
import Select from "../Select";
import { GroupCard } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";

const split = (s: string) => s.split(",").map((x) => x.trim()).filter(Boolean);

export default function Rules({ rules }: { rules: MarketRule[] }) {
  const { save } = useSettingPatch();
  const [draft, setDraft, dirty] = useDraft(rules);
  const edit = (i: number, patch: Partial<MarketRule>) => setDraft(draft.map((r, j) => (j === i ? { ...r, ...patch } : r)));
  const move = (i: number, by: number) => {
    const next = [...draft];
    const [r] = next.splice(i, 1);
    next.splice(i + by, 0, r);
    setDraft(next);
  };
  return (
    <GroupCard title="How urgent is it?" description="Rules, first match wins. A row that says now needs a price condition, or severe types and at least two sources: a model's opinion alone never makes it now. Quiet hours hold every alert.">
      <div className="mkset-scroll">
        <table className="mkset-rules" data-testid="rules">
          <thead>
            <tr>
              <th>Id</th>
              <th>Urgency</th>
              <th>Types (empty: any)</th>
              <th>Sources</th>
              <th>Watchlist</th>
              <th>Price</th>
              <th>New only</th>
              <th>Max age (min)</th>
              <th>Note</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {draft.map((r, i) => (
              <tr key={i} data-rule={r.id}>
                <td>
                  <input aria-label={`Rule ${i + 1} id`} value={r.id} onChange={(e) => edit(i, { id: e.target.value })} />
                </td>
                <td>
                  <Select aria-label={`Rule ${r.id} urgency`} value={r.urgency} onChange={(e) => edit(i, { urgency: e.target.value as MarketRule["urgency"] })}>
                    {["now", "soon", "digest", "drop"].map((u) => (
                      <option key={u} value={u}>
                        {u}
                      </option>
                    ))}
                  </Select>
                </td>
                <td>
                  <input aria-label={`Rule ${r.id} types`} defaultValue={(r.types ?? []).join(", ")} onBlur={(e) => edit(i, { types: split(e.target.value) })} />
                </td>
                <td>
                  <input type="number" min={0} className="mkset-num" aria-label={`Rule ${r.id} sources`} value={r.minSources ?? 0} onChange={(e) => edit(i, { minSources: Number(e.target.value) })} />
                </td>
                <td>
                  <input type="checkbox" aria-label={`Rule ${r.id} touches the watchlist`} checked={r.touches ?? false} onChange={(e) => edit(i, { touches: e.target.checked })} />
                </td>
                <td>
                  <input type="checkbox" aria-label={`Rule ${r.id} price event`} checked={r.price ?? false} onChange={(e) => edit(i, { price: e.target.checked })} />
                </td>
                <td>
                  <input type="checkbox" aria-label={`Rule ${r.id} new only`} checked={r.newOnly ?? false} onChange={(e) => edit(i, { newOnly: e.target.checked })} />
                </td>
                <td>
                  <input type="number" min={0} className="mkset-num" aria-label={`Rule ${r.id} max age`} value={r.maxAgeMin ?? ""} onChange={(e) => edit(i, { maxAgeMin: e.target.value === "" ? null : Number(e.target.value) })} />
                </td>
                <td>
                  <input aria-label={`Rule ${r.id} note`} value={r.note ?? ""} onChange={(e) => edit(i, { note: e.target.value })} />
                </td>
                <td className="mkset-item">
                  <button aria-label={`Move ${r.id} up`} disabled={i === 0} onClick={() => move(i, -1)}>
                    Up
                  </button>
                  <button aria-label={`Move ${r.id} down`} disabled={i === draft.length - 1} onClick={() => move(i, 1)}>
                    Down
                  </button>
                  <button aria-label={`Remove rule ${r.id}`} onClick={() => setDraft(draft.filter((_, j) => j !== i))}>
                    Remove
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <div className="row">
        <button onClick={() => setDraft([...draft, { id: `rule-${draft.length + 1}`, urgency: "digest", types: [], minSources: 0, touches: false, price: false, newOnly: false, maxAgeMin: null, note: "" }])}>Add a rule</button>
        <button onClick={() => setDraft(DEFAULT_RULES)}>Use the shipped table</button>
        <button className="primary" disabled={!dirty} onClick={() => void save("markets", { rules: draft })}>
          Save the table
        </button>
      </div>
    </GroupCard>
  );
}
