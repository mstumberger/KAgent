// Unit checks of the pure parts behind "Usage of one model" (usage.md section 18) and the chart's cost (13.2): which rows are a model's,
// the bars of a cost, the sums per currency, the price line. Run by scripts/test-model-usage-web.py with node: the repo has no web test
// runner, so the TypeScript is loaded by the web build's own tool (vite). One "PASS name" or "FAIL name" line for each check.
import { fileURLToPath } from "node:url";
import { runnerImport } from "../web/node_modules/vite/dist/node/index.js";

const load = async (path) => (await runnerImport(fileURLToPath(new URL(`../web/src/settings/${path}`, import.meta.url)), { configFile: false, logLevel: "error" })).module;
const { bySource, costsNothing, priceLine, rowsOfModel } = await load("sections/models/modelUsage.ts");
const { money, perDay, spentOf } = await load("usage/report.ts");

let failed = 0;
const check = (name, got, want) => {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"} unit: ${name}${ok ? "" : ` got ${JSON.stringify(got)}`}`);
};
const row = (day, provider, model, requests, cost, more = {}) => ({ day, provider, providerName: provider, model, source: "chat", requests, inputTokens: 10, outputTokens: 1, costUsd: more.currency && more.currency !== "USD" ? null : cost, cost, currency: cost === null ? "" : "USD", estimated: 0, unpriced: cost === null ? requests : 0, ...more });

const rows = [row("d1", "gw", "m", 1, 0.1), row("d1", "gw#work", "m", 2, 0.2), row("d1", "gw", "m-mini", 4, 1), row("d1", "gw2", "m", 8, 1), row("d1", "gw", "models/g", 16, null)];
check("a named credential's rows are the model's, a longer id and another provider's are not", rowsOfModel(rows, "gw", "m").map((r) => r.requests), [1, 2]);
check("the longer id keeps its own rows only", rowsOfModel(rows, "gw", "m-mini").map((r) => r.requests), [4]);
check("models/x and x are one model", rowsOfModel(rows, "gw", "g").map((r) => r.requests), [16]);

const days = ["d1", "d2"];
const bar = (list) => perDay(list, days, "cost").map((b) => [Math.round(b.total * 100) / 100, b.estimated, b.unpriced]);
check("cost: one currency is summed by day", bar([row("d1", "gw", "m", 1, 0.1), row("d1", "gw", "m", 1, 0.2), row("d2", "gw", "m", 1, 1.5)]), [[0.3, 0, 0], [1.5, 0, 0]]);
check("cost: a row with no known cost adds nothing and is counted as unknown", bar([row("d1", "gw", "m", 3, null)]), [[0, 0, 3], [0, 0, 0]]);
check("cost: estimates are counted", bar([row("d1", "gw", "m", 2, 0.4, { estimated: 2 })]), [[0.4, 2, 0], [0, 0, 0]]);
check("cost: a daemon of before has costUsd only", perDay([{ day: "d1", source: "chat", requests: 1, inputTokens: 1, outputTokens: 1, costUsd: 0.5 }], days, "cost")[0].total, 0.5);
check("requests and tokens are as before", [perDay(rows, days, "requests")[0].total, perDay(rows, days, "tokens")[0].total], [31, 55]);

const two = spentOf([row("d1", "gw", "m", 1, 1, { estimated: 1 }), row("d1", "gw", "m", 1, 2, { currency: "EUR" }), row("d1", "gw", "m", 1, null)]);
check("two currencies are two sums, never added", two, [{ currency: "EUR", amount: 2, estimated: false }, { currency: "USD", amount: 1, estimated: true }]);
check("a local model's free request has no currency", spentOf([row("d1", "loc", "q", 1, 0, { currency: "" })]), []);
check("nothing known is no sum, not zero", spentOf([row("d1", "gw", "m", 1, null)]), []);
check("money: two decimals, below a cent, another currency", [money(0.421, "USD"), money(0.001, "USD"), money(2, "EUR"), money(0.001, "EUR")], ["$0.42", "<$0.01", "2.00 EUR", "<0.01 EUR"]);

check("by source: only the sources that had a request", bySource([row("d1", "gw", "m", 1, 0.1), row("d1", "gw", "m", 2, null, { source: "task" })]).map((s) => [s.source, s.requests, s.spent.length, s.unpriced]), [["chat", 1, 1, 0], ["task", 2, 0, 2]]);
check("local: free unless the owner gave a price", [costsNothing(true, { tokenPrice: { local: true } }), costsNothing(true, {}), costsNothing(true, { tokenPrice: { price: {}, source: "owner" } }), costsNothing(false, { tokenPrice: null })], [true, true, false, false]);
const price = (source, currency = "USD") => ({ tokenPrice: { source, price: { inputPerMTok: "8.00", outputPerMTok: "40", currency } } });
check("price line: the amounts and where they come from", [priceLine(false, price("owner")), priceLine(false, price("template")), priceLine(false, price("list", "EUR"))], [
  "Price: $8.00 / $40.00 per million tokens (yours).",
  "Price: $8.00 / $40.00 per million tokens (the template).",
  "Price: 8.00 / 40 EUR per million tokens (the provider's list).",
]);
check("price line: none", [priceLine(false, { tokenPrice: null }), priceLine(false, {})], [null, null]);
process.exit(failed ? 1 : 0);
