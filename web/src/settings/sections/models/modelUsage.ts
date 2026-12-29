// The rows of the usage report that are one model's, and the words of its price (usage.md section 18). No request here, and nothing that
// needs the page: `scripts/model_usage_unit.mjs` checks this file with node.
import type { ModelRow } from "../../../api";
import { SOURCES, spentOf, type ReportRow, type Source, type Spent } from "../../usage/report";

const bare = (id: string) => id.replace(/^models\//, "");

/** The rows of this provider (its own account or a named credential's, `<id>#<name>`) and exactly this model (`models/x` and `x` are one). */
export function rowsOfModel(rows: ReportRow[], providerId: string, modelId: string): ReportRow[] {
  return rows.filter((r) => (r.provider === providerId || r.provider.startsWith(`${providerId}#`)) && bare(r.model) === bare(modelId));
}

export interface SourceRow {
  source: Source;
  requests: number;
  inputTokens: number;
  outputTokens: number;
  spent: Spent[];
  unpriced: number;
}

/** One row for each source that had a request, in the order of the chart's legend. */
export function bySource(rows: ReportRow[]): SourceRow[] {
  return SOURCES.map((source) => {
    const mine = rows.filter((r) => r.source === source);
    const sum = (n: (r: ReportRow) => number) => mine.reduce((s, r) => s + n(r), 0);
    return { source, requests: sum((r) => r.requests), inputTokens: sum((r) => r.inputTokens), outputTokens: sum((r) => r.outputTokens), spent: spentOf(mine), unpriced: sum((r) => r.unpriced ?? 0) };
  }).filter((s) => s.requests > 0);
}

/** A model of a local provider costs nothing, unless the owner gave it a price. */
export function costsNothing(local: boolean, model: Pick<ModelRow, "tokenPrice">): boolean {
  const price = model.tokenPrice;
  if (price && "local" in price) return true;
  return local && !(price && "price" in price);
}

const amount = (n: number) => (n > 0 && n < 0.01 ? "<$0.01" : `$${n.toFixed(2)}`);
const FROM = { owner: "yours", list: "the provider's list", template: "the template" } as const;

/** The price in use as one line, or null when there is none. A free (local) model has its own words. */
export function priceLine(local: boolean, model: Pick<ModelRow, "tokenPrice" | "details">): string | null {
  if (costsNothing(local, model)) return "Price: free, it runs on this machine or network.";
  const inUse = model.tokenPrice;
  if (inUse && "price" in inUse) {
    const { inputPerMTok, outputPerMTok, currency } = inUse.price;
    // The amounts are the daemon's decimal text: another currency is shown as written, with its name.
    const pair = currency === "USD" ? `${amount(Number(inputPerMTok))} / ${amount(Number(outputPerMTok))}` : `${inputPerMTok} / ${outputPerMTok} ${currency}`;
    return `Price: ${pair} per million tokens (${FROM[inUse.source]}).`;
  }
  // A daemon that does not say the price in use: the provider's own list, as the row shows it.
  const d = model.details;
  if (inUse === undefined && d?.inputPrice !== undefined && d.outputPrice !== undefined) {
    return `Price: ${amount(d.inputPrice)} / ${amount(d.outputPrice)} per million tokens (${FROM.list}).`;
  }
  return null;
}
