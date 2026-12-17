// The spend guard on the Usage page (spend.md section 6): its three amounts (the owner's: the agent cannot change them), what all model
// requests spent today, and the cost of each day and each conversation of the range, with the requests whose cost is unknown.
import { useEffect, useState } from "react";
import { api, type Settings } from "../../api";
import { applySettings } from "../../store";
import { GroupCard } from "../ui";

type CapKey = "askPerRequest" | "perConversationPerDay" | "perDay";

interface SpendView {
  currency: string;
  caps: Record<CapKey, string>;
  today: number;
  days: { day: string; cost: number; requests: number; estimated: number; unpriced: number }[];
  conversations: { conversation: string; title: string; cost: number; requests: number; unpriced: number }[];
}

const CAPS: { key: CapKey; label: string; hint: string }[] = [
  { key: "askPerRequest", label: "Ask over, per request", hint: "A request whose estimated input cost is over this asks first: Send, Summarize first or Cancel. Unattended work stops instead." },
  { key: "perConversationPerDay", label: "Per conversation per day", hint: "What one conversation, its subagents included, may spend in a day." },
  { key: "perDay", label: "Per day", hint: "What all model requests may spend in a day." },
];

const money = (n: number, currency: string) => `${n > 0 && n < 0.01 ? "< 0.01" : n.toFixed(2)} ${currency}`;
const unknown = (n: number) => (n > 0 ? `${n} unknown` : "");

/** One amount: saved when the field is left; a refused value stays in the field with the daemon's reason. */
function CapField({ cap, value, currency, onSaved }: { cap: (typeof CAPS)[number]; value: string; currency: string; onSaved: () => void }) {
  const [text, setText] = useState(value);
  const [error, setError] = useState("");
  useEffect(() => {
    setText(value);
  }, [value]);
  const save = async () => {
    if (text.trim() === value) return;
    setError("");
    try {
      applySettings(await api.put<Settings>("/api/settings", { spend: { [cap.key]: text.trim() } }));
      onSaved();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };
  return (
    <label className="up-cap" data-cap={cap.key}>
      <span className="up-cap-label">{cap.label}</span>
      <span className="row">
        <input type="text" inputMode="decimal" aria-label={cap.label} value={text} onChange={(e) => setText(e.target.value)} onBlur={() => void save()} />
        <span className="hint">{currency}</span>
      </span>
      <span className="hint">{cap.hint}</span>
      {error && (
        <span className="ui-inline-bad" role="alert">
          {error}
        </span>
      )}
    </label>
  );
}

export default function Spend({ from, to, moved }: { from: string; to: string; moved: string }) {
  const [view, setView] = useState<SpendView | null>(null);
  const [error, setError] = useState("");
  const [tick, setTick] = useState(0);
  useEffect(() => {
    let live = true;
    api.get<SpendView>(`/api/usage/spend?from=${from}&to=${to}`).then(
      (v) => {
        if (live) {
          setView(v);
          setError("");
        }
      },
      (e: unknown) => live && setError(e instanceof Error ? e.message : String(e)),
    );
    return () => {
      live = false;
    };
  }, [from, to, moved, tick]);
  const c = view?.currency ?? "";
  return (
    <GroupCard title="Spend" description="What model requests cost: reported by the provider, else estimated (≈) from the model's price per million tokens. A model with no price is unknown, never 0, and the guard cannot see it.">
      {error && (
        <span className="ui-inline-bad" role="alert">
          Could not read the spend: {error}
        </span>
      )}
      {view && (
        <>
          <div className="up-caps" role="group" aria-label="Spend guard">
            {CAPS.map((cap) => (
              <CapField key={cap.key} cap={cap} value={view.caps[cap.key]} currency={c} onSaved={() => setTick((t) => t + 1)} />
            ))}
          </div>
          <p className="up-totals" data-spend="today">
            Spent today by all model requests: ≈ {money(view.today, c)}
          </p>
          <div className="up-table-wrap">
            <table className="up-table" data-spend="days">
              <thead>
                <tr>
                  <th>Day</th>
                  <th className="num">Cost</th>
                  <th className="num">Requests</th>
                  <th className="num" title="Requests to a model with no price">Unknown</th>
                </tr>
              </thead>
              <tbody>
                {view.days.map((d) => (
                  <tr key={d.day} data-day={d.day}>
                    <td>{d.day}</td>
                    <td className="num">{`${d.estimated > 0 ? "≈ " : ""}${money(d.cost, c)}`}</td>
                    <td className="num">{d.requests}</td>
                    <td className="num">{unknown(d.unpriced)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div className="up-table-wrap">
            <table className="up-table" data-spend="conversations">
              <thead>
                <tr>
                  <th>Conversation</th>
                  <th className="num">Cost</th>
                  <th className="num">Requests</th>
                  <th className="num" title="Requests to a model with no price">Unknown</th>
                </tr>
              </thead>
              <tbody>
                {view.conversations.length === 0 && (
                  <tr>
                    <td colSpan={4} className="hint">
                      No conversation spent in this range.
                    </td>
                  </tr>
                )}
                {view.conversations.map((r) => (
                  <tr key={r.conversation} data-conversation={r.conversation}>
                    <td>{r.title || r.conversation.slice(0, 8)}</td>
                    <td className="num">≈ {money(r.cost, c)}</td>
                    <td className="num">{r.requests}</td>
                    <td className="num">{unknown(r.unpriced)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
    </GroupCard>
  );
}
