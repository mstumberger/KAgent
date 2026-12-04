// The card of a provider's limits (usage.md section 7): each limit as a bar with its percentage or used / total,
// when it resets and where the number comes from.
import { ageText, amount, credits, fraction, percent, resetText, sourceText, spentText, type Limit, type UsageProvider } from "../usage";
import "./usage.css";

/** One limit as a bar. */
export function LimitBar({ limit }: { limit: Limit }) {
  const f = fraction(limit);
  const reset = resetText(limit.resetsAt);
  const balance = limit.unit === "usd" || limit.unit === "credits";
  const when = reset ? `resets at ${reset}` : limit.note ? limit.note : balance ? "a balance: it does not reset" : "no reset time known";
  return (
    <div className={`uc-limit uc-${limit.level}${limit.stale ? " uc-stale" : ""}`} data-limit={limit.id} data-stale={limit.stale ? "true" : undefined}>
      <div className="uc-line">
        <span className="uc-name">{limit.name}</span>
        <span className="uc-amount">{amount(limit)}</span>
        <span className="uc-pct">{percent(limit)}</span>
      </div>
      <div className="uc-bar" role="progressbar" aria-label={limit.name} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(f * 100)}>
        <i style={{ width: `${Math.round(f * 100)}%` }} />
      </div>
      <div className="uc-meta">
        {when} · {sourceText(limit)}
        {limit.scope === "freeModels" && <span data-scope="freeModels"> · free models (ids ending in :free) only</span>}
        {limit.stale && <span data-old> · asked {ageText(limit.askedAt)}: old, not used to decide</span>}
      </div>
    </div>
  );
}

/** What the provider's answers said they cost, today and this month; nothing when none did. */
export function Spent({ provider }: { provider: UsageProvider }) {
  const text = spentText(provider.today, provider.month);
  if (!text) return null;
  return (
    <span className="uc-spent" data-spent title="As the provider reports it on its answers: not an estimate, and other apps using the same key are not included">
      {text}
      {provider.billedFrom ? ` · billed from ${provider.billedFrom}` : ""}
    </span>
  );
}

/** What the provider's quota endpoint said, in words: how long ago, "no limit on this key", the key's own use, what was refused, a failure. */
export function QuotaNote({ provider }: { provider: UsageProvider }) {
  const q = provider.quota;
  if (!q) return null;
  const parts = q.usage ? ([["in all", q.usage.total], ["today", q.usage.today], ["this week", q.usage.week], ["this month", q.usage.month]] as const).filter(([, n]) => n !== null) : [];
  return (
    <span className="uc-quota" data-quota={q.kind}>
      <span className={q.stale ? "uc-quota-old" : ""} data-asked>
        {q.askedAt ? `Asked from ${q.who} ${ageText(q.askedAt)}${q.stale ? " (old)" : ""}` : `Not asked from ${q.who} yet`}
      </span>
      {q.noLimit && <span data-no-limit>No limit on this key</span>}
      {parts.length > 0 && <span data-key-usage>Used on this key: {parts.map(([w, n]) => `${w} ${credits(Math.round((n as number) * 100))}`).join(", ")}</span>}
      {q.refused.map((r) => (
        <span key={r} className="uc-quota-bad" data-refused>
          Not shown: {r}
        </span>
      ))}
      {q.error && (
        <span className="uc-quota-bad" data-quota-error>
          The last ask failed: {q.error}
          {q.backoffSeconds ? ` Next try in ${q.backoffSeconds} s.` : ""}
        </span>
      )}
    </span>
  );
}

export default function UsageCard({ provider }: { provider: UsageProvider }) {
  return (
    <span className="uc" role="group" aria-label={`${provider.name} limits`}>
      <span className="uc-title">{provider.name}</span>
      {provider.limits.length === 0 ? (
        provider.quota?.noLimit ? null : <span className="uc-none">{provider.local ? "Local: no limits." : "No limit known."}</span>
      ) : (
        provider.limits.map((l) => <LimitBar key={l.id} limit={l} />)
      )}
      <QuotaNote provider={provider} />
      <Spent provider={provider} />
    </span>
  );
}

/** The thin bar of a provider row in Settings -> Models: its tightest limit and the percentage. */
export function UsageBar({ limit }: { limit: Limit | null | undefined }) {
  if (!limit) return null;
  const f = fraction(limit);
  return (
    <span className={`ur-bar uc-${limit.level}`} title={`${limit.name}: ${percent(limit)}`} data-level={limit.level}>
      <span className="uc-bar" aria-hidden="true">
        <i style={{ width: `${Math.round(f * 100)}%` }} />
      </span>
      <span className="ur-bar-pct">{percent(limit)}</span>
    </span>
  );
}
