// The price of a model's tokens in the model dialog (spend.md section 1): per million tokens for input, output, cache read and cache
// write, in one currency. Empty input and output: no price of yours; the price in use is then the provider's list, the template's, or
// none (a local model is free). The spend guard and the cost of every request read it.
import type { ReactNode } from "react";
import type { ModelRow } from "../../../api";
import type { ModelDraft } from "./modelDraft";

/** The price in use as the row says it: the amounts and where they come from, or why there is none. */
export function priceInUseText(model: ModelRow | undefined): string {
  const inUse = model?.tokenPrice;
  if (inUse === undefined) return "";
  if (inUse === null) return "No price: the cost of its requests is unknown and the spend guard cannot see it.";
  if ("local" in inUse) return "On this machine or network: free.";
  const p = inUse.price;
  const from = inUse.source === "owner" ? "yours" : inUse.source === "list" ? "from the provider's list" : "from the template (the provider's documentation)";
  const cache = [p.cacheReadPerMTok ? `cache read ${p.cacheReadPerMTok}` : "", p.cacheWritePerMTok ? `cache write ${p.cacheWritePerMTok}` : ""].filter(Boolean).join(", ");
  return `In use (${from}): input ${p.inputPerMTok}, output ${p.outputPerMTok}${cache ? `, ${cache}` : ""} ${p.currency} per million tokens.`;
}

type Part = "input" | "output" | "cacheRead" | "cacheWrite";
const PARTS: { key: Part; label: string; placeholder: string }[] = [
  { key: "input", label: "Input", placeholder: "no price" },
  { key: "output", label: "Output", placeholder: "no price" },
  { key: "cacheRead", label: "Cache read", placeholder: "as input" },
  { key: "cacheWrite", label: "Cache write", placeholder: "as input" },
];

export default function TokenPriceBlock({ draft, model, update, described, message }: { draft: ModelDraft; model?: ModelRow; update: (d: ModelDraft) => void; described: object; message: ReactNode }) {
  const t = draft.tokenPrice;
  const set = (patch: Partial<ModelDraft["tokenPrice"]>) => update({ ...draft, tokenPrice: { ...t, ...patch } });
  return (
    <div className="md-block md-price" role="group" aria-label="Price per million tokens" data-field="tokenPrice" tabIndex={-1} {...described}>
      <span className="md-label">Price per million tokens</span>
      <div className="md-price-row">
        {PARTS.map((part) => (
          <input key={part.key} type="text" inputMode="decimal" aria-label={`${part.label} price per million tokens`} title={part.label} placeholder={`${part.label}: ${part.placeholder}`} value={t[part.key]} onChange={(e) => set({ [part.key]: e.target.value })} />
        ))}
        <input type="text" aria-label="Token price currency" className="md-currency" maxLength={3} value={t.currency} onChange={(e) => set({ currency: e.target.value.toUpperCase() })} />
      </div>
      <span className="hint" data-price-in-use>
        {priceInUseText(model)} Empty input and output: the list&apos;s or the template&apos;s price is used where there is one. A cache part left empty is charged at the input price.
      </span>
      {message}
    </div>
  );
}
